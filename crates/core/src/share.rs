//! The Wi-Fi remote: a small web page, served on the local network, that shows the clock to
//! anyone with the address and controls it for anyone who also has the pairing code.
//!
//! It runs only while a [`Share`] is alive. Requests are tiny and few, so this is a plain
//! one-request-per-connection server with hard limits on size, time and connection count.

use std::{
    io::{self, Read, Write},
    net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use async_channel::{Receiver, Sender};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{Command, Phase, Slot};

/// Tried first, so the address is usually the same from one day to the next.
pub const PORT: u16 = 7420;

const MAX_HEAD: usize = 8 * 1024;
const MAX_BODY: usize = 256;
const MAX_CONNECTIONS: usize = 32;
const MAX_PAIRED: usize = 16;
const REQUEST_TIME: Duration = Duration::from_secs(5);
/// After this many wrong codes in a row, pairing pauses for `LOCKOUT`.
const MAX_WRONG: u32 = 5;
const LOCKOUT: Duration = Duration::from_secs(30);

pub struct Share {
    addr: SocketAddr,
    shared: Arc<Shared>,
}

struct Shared {
    code: String,
    slot: Mutex<Option<Slot>>,
    pairing: Mutex<Pairing>,
    commands: Sender<Command>,
    connections: AtomicUsize,
    stopped: AtomicBool,
}

#[derive(Default)]
struct Pairing {
    tokens: Vec<String>,
    wrong: u32,
    locked_until: Option<Instant>,
}

impl Share {
    /// Start serving on `ip`, at `port` or, if that is taken, any free one. Commands from paired
    /// phones arrive on the receiver, which closes when the share is dropped.
    pub fn start(ip: IpAddr, port: u16) -> anyhow::Result<(Self, Receiver<Command>)> {
        let listener = TcpListener::bind((ip, port)).or_else(|_| TcpListener::bind((ip, 0)))?;
        let addr = listener.local_addr()?;
        let (commands, receiver) = async_channel::bounded(32);
        let shared = Arc::new(Shared {
            code: pairing_code()?,
            slot: Mutex::default(),
            pairing: Mutex::default(),
            commands,
            connections: AtomicUsize::new(0),
            stopped: AtomicBool::new(false),
        });
        thread::Builder::new().name("wifi-remote".into()).spawn({
            let shared = shared.clone();
            move || serve(listener, shared)
        })?;
        Ok((Self { addr, shared }, receiver))
    }

    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    pub fn code(&self) -> &str {
        &self.shared.code
    }

    /// How many phones have paired since sharing began.
    pub fn paired(&self) -> usize {
        lock(&self.shared.pairing).tokens.len()
    }

    /// Say what the page should show.
    pub fn publish(&self, slot: Option<&Slot>) {
        *lock(&self.shared.slot) = slot.cloned();
    }
}

impl Drop for Share {
    fn drop(&mut self) {
        self.shared.stopped.store(true, Ordering::SeqCst);
        self.shared.commands.close();
        // The server is waiting for a connection; give it one so it notices.
        let _ = TcpStream::connect_timeout(&self.addr, Duration::from_millis(200));
    }
}

/// This computer's address on the local network, if it is on one.
pub fn local_ip() -> Option<IpAddr> {
    // Connecting a UDP socket sends nothing; it only picks the route, and so the address.
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    let ip = socket.local_addr().ok()?.ip();
    (!ip.is_unspecified() && !ip.is_loopback()).then_some(ip)
}

/// Six digits, evenly distributed.
fn pairing_code() -> anyhow::Result<String> {
    // The largest multiple of a million below 2^32: values above it would favour low codes.
    const LIMIT: u32 = u32::MAX - u32::MAX % 1_000_000;
    loop {
        let n = getrandom::u32()?;
        if n < LIMIT {
            return Ok(format!("{:06}", n % 1_000_000));
        }
    }
}

fn token() -> anyhow::Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// A panic while holding one of these leaves the value usable, so carry on.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn serve(listener: TcpListener, shared: Arc<Shared>) {
    for stream in listener.incoming() {
        if shared.stopped.load(Ordering::SeqCst) {
            return;
        }
        let Ok(stream) = stream else {
            // Usually out of file handles. Pausing beats spinning.
            thread::sleep(Duration::from_millis(50));
            continue;
        };
        if shared.connections.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
            shared.connections.fetch_sub(1, Ordering::SeqCst);
            continue;
        }
        let worker = shared.clone();
        let spawned = thread::Builder::new()
            .name("wifi-remote-request".into())
            .spawn(move || {
                let _ = answer(stream, &worker);
                worker.connections.fetch_sub(1, Ordering::SeqCst);
            });
        if spawned.is_err() {
            shared.connections.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

struct Request {
    method: String,
    path: String,
    token: Option<String>,
    body: Vec<u8>,
}

struct Response {
    status: &'static str,
    kind: &'static str,
    body: String,
}

impl Response {
    fn json(status: &'static str, body: Value) -> Self {
        Self {
            status,
            kind: "application/json",
            body: body.to_string(),
        }
    }

    fn error(status: &'static str, message: &str) -> Self {
        Self::json(status, json!({ "error": message }))
    }
}

fn answer(mut stream: TcpStream, shared: &Shared) -> io::Result<()> {
    stream.set_write_timeout(Some(REQUEST_TIME))?;
    let response = match read_request(&mut stream)? {
        Some(request) => respond(&request, shared),
        None => Response::error("400 Bad Request", "That request could not be read."),
    };
    write!(
        stream,
        "HTTP/1.1 {}\r\n\
         Content-Type: {}; charset=utf-8\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n\
         Cache-Control: no-store\r\n\
         X-Content-Type-Options: nosniff\r\n\
         Referrer-Policy: no-referrer\r\n\
         Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; \
         script-src 'unsafe-inline'; connect-src 'self'; base-uri 'none'; \
         form-action 'none'; frame-ancestors 'none'\r\n\r\n{}",
        response.status,
        response.kind,
        response.body.len(),
        response.body
    )?;
    stream.flush()
}

/// Read one request, or `None` if it is malformed or over a limit.
fn read_request(stream: &mut TcpStream) -> io::Result<Option<Request>> {
    let deadline = Instant::now() + REQUEST_TIME;
    let mut data = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    // Each read gets only the time left, so a trickle of bytes cannot hold the connection open.
    let mut read_more = |data: &mut Vec<u8>| -> io::Result<bool> {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        stream.set_read_timeout(Some(left))?;
        let n = stream.read(&mut chunk)?;
        data.extend_from_slice(&chunk[..n]);
        Ok(n > 0)
    };

    let head_end = loop {
        if let Some(at) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            break at;
        }
        if data.len() > MAX_HEAD || !read_more(&mut data)? {
            return Ok(None);
        }
    };

    let Ok(head) = std::str::from_utf8(&data[..head_end]) else {
        return Ok(None);
    };
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or_default().split(' ');
    let (Some(method), Some(target)) = (first.next(), first.next()) else {
        return Ok(None);
    };
    let (method, path) = (
        method.to_string(),
        target.split('?').next().unwrap_or_default().to_string(),
    );

    let (mut token, mut length) = (None, 0);
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            return Ok(None);
        };
        let value = value.trim();
        if name.eq_ignore_ascii_case("content-length") {
            match value.parse::<usize>() {
                Ok(n) if n <= MAX_BODY => length = n,
                _ => return Ok(None),
            }
        } else if name.eq_ignore_ascii_case("authorization") {
            token = value.strip_prefix("Bearer ").map(str::to_string);
        }
    }

    let body_start = head_end + 4;
    while data.len() < body_start + length {
        if !read_more(&mut data)? {
            return Ok(None);
        }
    }
    Ok(Some(Request {
        method,
        path,
        token,
        body: data[body_start..body_start + length].to_vec(),
    }))
}

fn respond(request: &Request, shared: &Shared) -> Response {
    match (request.method.as_str(), request.path.as_str()) {
        ("GET", "/") => Response {
            status: "200 OK",
            kind: "text/html",
            body: PAGE.into(),
        },
        ("GET", "/state") => {
            let slot = lock(&shared.slot).clone();
            Response::json("200 OK", state(slot.as_ref(), crate::now()))
        }
        ("POST", "/pair") => pair(&request.body, shared),
        ("POST", "/command") => command(request, shared),
        _ => Response::error("404 Not Found", "There is nothing here."),
    }
}

fn state(slot: Option<&Slot>, now: i64) -> Value {
    let Some(slot) = slot else {
        return json!({ "slot": null });
    };
    let phase = match slot.phase {
        Phase::Ready => "ready",
        Phase::Running { .. } if slot.is_time_up(now) => "overtime",
        Phase::Running { .. } => "running",
        Phase::Paused { .. } => "paused",
        Phase::Stopped { .. } => "stopped",
    };
    json!({ "slot": {
        "title": slot.plan.title,
        "clock": slot.face(now),
        "phase": phase,
        "alarm": slot.is_alarm(now),
        "progress": slot.progress(now),
    }})
}

fn pair(body: &[u8], shared: &Shared) -> Response {
    #[derive(Deserialize)]
    struct Body {
        code: String,
    }
    let Ok(Body { code }) = serde_json::from_slice(body) else {
        return Response::error("400 Bad Request", "Enter the 6-digit code.");
    };

    let mut pairing = lock(&shared.pairing);
    if let Some(until) = pairing.locked_until {
        if Instant::now() < until {
            return Response::error(
                "429 Too Many Requests",
                "Too many wrong codes. Wait 30 seconds, then try again.",
            );
        }
        pairing.locked_until = None;
        pairing.wrong = 0;
    }
    if code != shared.code {
        pairing.wrong += 1;
        if pairing.wrong >= MAX_WRONG {
            pairing.locked_until = Some(Instant::now() + LOCKOUT);
        }
        return Response::error(
            "403 Forbidden",
            "That code does not match. Check it in Timer App.",
        );
    }
    let Ok(token) = token() else {
        return Response::error("500 Internal Server Error", "Pairing failed. Try again.");
    };
    pairing.wrong = 0;
    if pairing.tokens.len() >= MAX_PAIRED {
        pairing.tokens.remove(0);
    }
    pairing.tokens.push(token.clone());
    Response::json("200 OK", json!({ "token": token }))
}

fn command(request: &Request, shared: &Shared) -> Response {
    #[derive(Deserialize)]
    struct Body {
        command: Command,
    }
    let paired = request
        .token
        .as_ref()
        .is_some_and(|token| lock(&shared.pairing).tokens.contains(token));
    if !paired {
        return Response::error("401 Unauthorized", "Pair this phone again.");
    }
    let Ok(Body { command }) = serde_json::from_slice(&request.body) else {
        return Response::error("400 Bad Request", "That is not something the timer can do.");
    };
    match shared.commands.try_send(command) {
        Ok(()) => Response::json("200 OK", json!({})),
        Err(_) => Response::error("503 Service Unavailable", "Timer App is busy. Try again."),
    }
}

/// The page itself, in the app's own colours. Titles are only ever set as text, never as HTML.
const PAGE: &str = r##"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover">
<title>Timer App</title>
<style>
:root {
  color-scheme: light;
  --housing: #e9c3c9; --flap: #2d2333; --flap-low: #261d2c; --numeral: #fdf6f5;
  --ink: #2d2333; --quiet: #66485a; --line: #c9949f;
}
@media (prefers-color-scheme: dark) {
  :root {
    color-scheme: dark;
    --housing: #33273a; --flap: #18111c; --flap-low: #130d16; --numeral: #f6d3d8;
    --ink: #f6e6e8; --quiet: #c3a3b0; --line: #66506d;
  }
}
* { box-sizing: border-box; margin: 0; }
body {
  min-height: 100vh; min-height: 100dvh;
  display: grid; grid-template-rows: 1fr auto;
  background: var(--housing); color: var(--ink);
  font: 1.0625rem/1.45 system-ui, sans-serif;
  overflow-wrap: break-word;
  padding: max(1rem, env(safe-area-inset-top)) max(1rem, env(safe-area-inset-right))
           max(1rem, env(safe-area-inset-bottom)) max(1rem, env(safe-area-inset-left));
}
body.alarm { --housing: #b3122b; --ink: #fff; --quiet: #ffe1e4; --line: #e98997; }
main { align-self: center; text-align: center; width: 100%; max-width: 60rem; margin-inline: auto; }
#clock { display: flex; justify-content: center; gap: 1.2%; }
#clock span {
  flex: 0 1 20%; container-type: inline-size; aspect-ratio: 2 / 3; border-radius: 8% / 5.4%;
  display: grid; place-items: center;
  color: var(--numeral); font-weight: 700; font-variant-numeric: tabular-nums;
  background: linear-gradient(var(--flap) 49.4%, var(--housing) 49.4% 50.6%, var(--flap-low) 50.6%);
}
#clock span b { font-size: 120cqi; line-height: 1; }
#clock.long span { flex-basis: 14%; }
#clock i { flex: 0 0 4%; display: grid; align-content: space-evenly; justify-items: center; }
#clock i::before, #clock i::after { content: ""; width: 60%; aspect-ratio: 1; background: var(--ink); }
/* The plus in front of overtime. */
#clock em {
  flex: 0 0 6%; align-self: center; aspect-ratio: 1;
  background:
    linear-gradient(var(--ink), var(--ink)) center / 100% 22% no-repeat,
    linear-gradient(var(--ink), var(--ink)) center / 22% 100% no-repeat;
}
h1 { font-size: 1.5rem; line-height: 1.25; margin-top: 1.5rem; text-wrap: balance; }
#status, .hint { color: var(--quiet); }
footer { width: 100%; max-width: 28rem; margin-inline: auto; padding-top: 1.5rem; }
button, input {
  font: inherit; min-height: 3rem; border-radius: .5rem; border: 1px solid var(--line);
  background: none; color: var(--ink); padding: .5rem 1rem;
}
button { font-weight: 600; cursor: pointer; }
button.main { background: var(--flap); color: var(--numeral); border-color: var(--flap); }
button:disabled { opacity: .45; cursor: default; }
:focus-visible { outline: 3px solid var(--ink); outline-offset: 2px; }
#controls { display: grid; grid-template-columns: repeat(3, 1fr); gap: .625rem; }
#controls .main { grid-column: 1 / -1; min-height: 4rem; font-size: 1.25rem; }
#pair p { margin: .125rem 0 .5rem; }
#pair div { display: flex; gap: .625rem; }
#pair input { flex: 1; min-width: 0; font-size: 1.25rem; letter-spacing: .3em; }
label { font-weight: 600; }
#message { min-height: 1.5em; margin-top: .5rem; }
[hidden] { display: none !important; }
/* A phone on its side: the controls sit beside the clock, not below the fold. */
@media (orientation: landscape) and (max-height: 30rem) {
  body { grid-template: 1fr / 3fr 2fr; align-items: center; gap: 1.5rem; }
  h1 { font-size: 1.25rem; margin-top: 1rem; }
  footer { padding-top: 0; }
}
</style>
</head>
<body>
<main>
  <div id="clock" role="timer" aria-label="No time slot"></div>
  <h1 id="title">Connecting</h1>
  <p id="status"></p>
</main>
<footer>
  <form id="pair" hidden>
    <label for="code">Control this timer</label>
    <p class="hint" id="hint">Enter the 6-digit code shown in Timer App.</p>
    <div>
      <input id="code" type="text" inputmode="numeric" pattern="\d{6}" maxlength="6"
             autocomplete="off" aria-describedby="hint" required>
      <button class="main">Pair</button>
    </div>
  </form>
  <div id="controls" hidden>
    <button class="main" id="go">Start</button>
    <button data-command="stop">Stop</button>
    <button data-command="reset">Reset</button>
    <button data-command="next">Next slot</button>
  </div>
  <p id="message" role="alert"></p>
</footer>
<script>
const $ = id => document.getElementById(id);
const KEY = "timer-app-token";
let token = sessionStorage.getItem(KEY), shown = "", go = "restart", timer;

// What the large button does next, and the line under the title, for each phase.
const PHASES = {
  ready: ["Start", "restart", "Ready to start"],
  running: ["Pause", "pause", "Running"],
  paused: ["Continue", "continue", "Paused"],
  stopped: ["Restart", "restart", "Stopped"],
  overtime: ["Pause", "pause", "Over time"],
};

function setToken(value) {
  token = value;
  value ? sessionStorage.setItem(KEY, value) : sessionStorage.removeItem(KEY);
  $("pair").hidden = !!value;
  $("controls").hidden = !value;
}

function draw(text) {
  if (text === shown) return;
  shown = text;
  $("clock").className = text.length > 5 ? "long" : "";
  $("clock").setAttribute("aria-label", text || "No time slot");
  $("clock").replaceChildren(...[...text].map(c => {
    if (c === ":") return document.createElement("i");
    if (c === "+") return document.createElement("em");
    const flap = document.createElement("span"), digit = document.createElement("b");
    digit.textContent = c;
    flap.append(digit);
    return flap;
  }));
}

async function refresh() {
  clearTimeout(timer);
  let wait = 1000;
  try {
    const { slot } = await (await fetch("/state", { signal: AbortSignal.timeout(4000) })).json();
    draw(slot ? slot.clock : "");
    $("title").textContent = slot ? slot.title : "No time slot yet";
    document.body.classList.toggle("alarm", !!slot && slot.alarm);
    const [label, command, status] = PHASES[slot ? slot.phase : "ready"];
    $("go").textContent = label;
    go = command;
    $("status").textContent = slot ? status : "Add one in Timer App.";
    $("controls").querySelectorAll("button").forEach(b => b.disabled = !slot);
    if (slot && (slot.phase === "running" || slot.phase === "overtime")) wait = 250;
  } catch {
    $("status").textContent = "Lost the connection. Check that sharing is on in Timer App.";
    document.body.classList.remove("alarm");
  }
  timer = setTimeout(refresh, wait);
}

async function post(path, body) {
  const response = await fetch(path, {
    method: "POST",
    headers: token ? { Authorization: "Bearer " + token } : {},
    body: JSON.stringify(body),
  });
  const data = await response.json();
  if (response.status === 401) setToken(null);
  if (!response.ok) throw new Error(data.error);
  return data;
}

async function attempt(work) {
  $("message").textContent = "";
  try { await work(); }
  catch (e) {
    $("message").textContent = e instanceof TypeError ? "Timer App did not answer. Try again." : e.message;
  }
}

$("pair").addEventListener("submit", event => {
  event.preventDefault();
  attempt(async () => {
    setToken((await post("/pair", { code: $("code").value })).token);
    $("code").value = "";
    $("go").focus();
  });
});
$("controls").addEventListener("click", event => {
  const button = event.target.closest("button");
  if (!button) return;
  attempt(async () => {
    await post("/command", { command: button.id === "go" ? go : button.dataset.command });
    setTimeout(refresh, 60);
  });
});
setToken(token);
refresh();
</script>
</body>
</html>
"##;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Direction, SlotPlan};

    #[test]
    fn phones_see_overtime_counting_up_in_red() {
        let mut slot = Slot::new(1, SlotPlan::new("Talk", 60, Direction::Down));
        slot.start(0);
        let shown = state(Some(&slot), 65_000);
        assert_eq!(shown["slot"]["phase"], "overtime");
        assert_eq!(shown["slot"]["clock"], "+00:05");
        assert_eq!(shown["slot"]["alarm"], true);
    }

    fn start() -> (Share, Receiver<Command>) {
        Share::start(Ipv4Addr::LOCALHOST.into(), 0).unwrap()
    }

    fn send(share: &Share, raw: &str) -> String {
        let mut stream = TcpStream::connect(share.addr).unwrap();
        stream.write_all(raw.as_bytes()).unwrap();
        let mut reply = String::new();
        stream.read_to_string(&mut reply).unwrap();
        reply
    }

    fn post(share: &Share, path: &str, token: &str, body: &str) -> String {
        send(
            share,
            &format!(
                "POST {path} HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {token}\r\n\
                 Content-Length: {}\r\n\r\n{body}",
                body.len()
            ),
        )
    }

    fn pair(share: &Share) -> String {
        let reply = post(
            share,
            "/pair",
            "",
            &format!(r#"{{"code":"{}"}}"#, share.code()),
        );
        assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
        let body: Value = serde_json::from_str(reply.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        body["token"].as_str().unwrap().to_string()
    }

    #[test]
    fn anyone_can_watch() {
        let (share, _commands) = start();
        let reply = send(&share, "GET /state HTTP/1.1\r\nHost: x\r\n\r\n");
        assert!(reply.ends_with(r#"{"slot":null}"#), "{reply}");

        let mut slot = Slot::new(1, SlotPlan::new("Talk", 60, Direction::Down));
        slot.start(crate::now());
        share.publish(Some(&slot));
        let reply = send(&share, "GET /state HTTP/1.1\r\nHost: x\r\n\r\n");
        assert!(reply.contains(r#""phase":"running""#), "{reply}");
        assert!(send(&share, "GET / HTTP/1.1\r\n\r\n").contains("<!DOCTYPE html>"));
    }

    #[test]
    fn only_a_paired_phone_can_control() {
        let (share, commands) = start();
        let body = r#"{"command":"pause"}"#;
        assert!(post(&share, "/command", "", body).starts_with("HTTP/1.1 401"));
        assert!(post(&share, "/command", "guess", body).starts_with("HTTP/1.1 401"));
        assert!(commands.try_recv().is_err());

        let token = pair(&share);
        assert_eq!(share.paired(), 1);
        assert!(post(&share, "/command", &token, body).starts_with("HTTP/1.1 200"));
        assert_eq!(commands.try_recv().unwrap(), Command::Pause);
        let nonsense = r#"{"command":"explode"}"#;
        assert!(post(&share, "/command", &token, nonsense).starts_with("HTTP/1.1 400"));
    }

    #[test]
    fn wrong_codes_lock_pairing_even_for_the_right_one() {
        let (share, _commands) = start();
        for _ in 0..MAX_WRONG {
            let reply = post(&share, "/pair", "", r#"{"code":"nope"}"#);
            assert!(reply.starts_with("HTTP/1.1 403"), "{reply}");
        }
        let right = format!(r#"{{"code":"{}"}}"#, share.code());
        assert!(post(&share, "/pair", "", &right).starts_with("HTTP/1.1 429"));
        assert_eq!(share.paired(), 0);
    }

    #[test]
    fn refuses_bad_requests() {
        let (share, _commands) = start();
        let oversized = "POST /pair HTTP/1.1\r\nContent-Length: 999999\r\n\r\n";
        assert!(send(&share, oversized).starts_with("HTTP/1.1 400"));
        assert!(send(&share, "nonsense\r\n\r\n").starts_with("HTTP/1.1 400"));
        assert!(send(&share, "GET /../secret HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 404"));
    }

    #[test]
    fn stops_listening_when_dropped() {
        let (share, commands) = start();
        let addr = share.addr;
        drop(share);
        assert!(commands.is_closed());
        let gone = (0..50).any(|_| {
            thread::sleep(Duration::from_millis(20));
            TcpStream::connect(addr).is_err()
        });
        assert!(gone, "the port should be released");
    }

    #[test]
    fn codes_are_six_digits() {
        for _ in 0..50 {
            let code = pairing_code().unwrap();
            assert!(code.len() == 6 && code.bytes().all(|b| b.is_ascii_digit()));
        }
    }
}
