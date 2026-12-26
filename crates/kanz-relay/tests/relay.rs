//! What the relay does to two ends that know nothing of it.

use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::thread;
use std::time::{Duration, Instant};

use kanz_relay::{Does, Relay, Rule};

const ANSWER: &[u8] = b"0123456789";

/// Answers every request with the same ten bytes, and keeps the connection open for a second.
fn server() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = listener.local_addr().unwrap();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            thread::spawn(move || {
                let mut asked = [0; 100];
                let _ = stream.read(&mut asked);
                let _ = stream.write_all(ANSWER);
                thread::sleep(Duration::from_secs(1));
            });
        }
    });
    at
}

/// What comes back, and whether the connection was closed after it.
fn ask(relay: &Relay, path: &str) -> (Vec<u8>, bool) {
    let mut stream = TcpStream::connect(relay.address()).unwrap();
    let patience = Some(Duration::from_millis(400));
    stream.set_read_timeout(patience).unwrap();
    let _ = stream.write_all(format!("GET {path} HTTP/1.1\r\n\r\n").as_bytes());
    let mut came = Vec::new();
    let mut part = [0; 100];
    loop {
        match stream.read(&mut part) {
            Ok(0) => return (came, true),
            Ok(bytes) => came.extend_from_slice(&part[..bytes]),
            Err(error) => {
                let waits = matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut);
                return (came, !waits);
            }
        }
    }
}

#[test]
fn it_passes_on_what_no_rule_is_for() {
    let relay = Relay::start(server()).unwrap();
    relay.set([Rule::once("/file", Does::CutsAfter(0))]);
    assert_eq!(ask(&relay, "/log"), (ANSWER.to_vec(), false));
    let passed = relay.passed();
    assert_eq!(passed.len(), 1);
    assert_eq!(passed[0].line, "GET /log HTTP/1.1");
    assert_eq!(passed[0].answered, 10);
}

#[test]
fn it_cuts_at_any_byte() {
    let relay = Relay::start(server()).unwrap();
    for bytes in 0..=10 {
        relay.set([Rule::once("/file", Does::CutsAfter(bytes))]);
        let expected = &ANSWER[..usize::try_from(bytes).unwrap()];
        assert_eq!(ask(&relay, "/file"), (expected.to_vec(), true), "{bytes}");
    }
    assert_eq!(
        ask(&relay, "/file"),
        (ANSWER.to_vec(), false),
        "it was once"
    );
}

#[test]
fn it_goes_silent_and_waits() {
    let relay = Relay::start(server()).unwrap();
    relay.set([
        Rule::always("/silent", Does::IsSilentAfter(4)),
        Rule::always("", Does::Waits(Duration::from_millis(200))),
    ]);
    assert_eq!(ask(&relay, "/silent"), (b"0123".to_vec(), false));
    let begun = Instant::now();
    assert_eq!(ask(&relay, "/slow").0, ANSWER);
    assert!(begun.elapsed() >= Duration::from_millis(200));
}

#[test]
fn it_loses_a_request() {
    let relay = Relay::start(server()).unwrap();
    relay.set([Rule::once("/file", Does::Loses)]);
    assert_eq!(ask(&relay, "/file"), (Vec::new(), false));
    assert!(relay.passed().is_empty(), "it got there");
    assert_eq!(ask(&relay, "/file").0, ANSWER);
}

/// Of a request that is cut the main server gets the beginning, whether the end was in the first part or not.
#[test]
fn it_cuts_what_is_asked_at_any_byte() {
    let main = TcpListener::bind("127.0.0.1:0").unwrap();
    let relay = Relay::start(main.local_addr().unwrap()).unwrap();
    let line = b"POST /one HTTP/1.1\r\n";
    for bytes in [0, 5, 20, 23, 27] {
        relay.set([]);
        relay.add(Rule::once("/one", Does::CutsTheRequestAfter(bytes)));
        let mut stream = TcpStream::connect(relay.address()).unwrap();
        stream.write_all(line).unwrap();
        let (mut there, _) = main.accept().unwrap();
        // It may be closed by now.
        let _ = stream.write_all(b"the body");
        let mut asked = Vec::new();
        let _ = there.read_to_end(&mut asked);
        let whole = [&line[..], b"the body"].concat();
        assert_eq!(asked, whole[..usize::try_from(bytes).unwrap()], "{bytes}");
        assert_eq!(stream.read(&mut [0; 10]).unwrap_or(0), 0, "it was cut");
    }
}

#[test]
fn it_ends_what_is_open_and_lets_nobody_in() {
    let relay = Relay::start(server()).unwrap();
    let mut stream = TcpStream::connect(relay.address()).unwrap();
    stream.write_all(b"GET /log HTTP/1.1\r\n\r\n").unwrap();
    let mut answer = [0; 10];
    stream.read_exact(&mut answer).unwrap();
    relay.close();
    assert_eq!(stream.read(&mut answer).unwrap_or(0), 0, "it was cut");
    assert_eq!(ask(&relay, "/log"), (Vec::new(), true));
    relay.open();
    assert_eq!(ask(&relay, "/log").0, ANSWER);
}

/// A network that is gone brings no request either.
#[test]
fn nothing_that_is_asked_gets_there_while_it_is_held() {
    let main = TcpListener::bind("127.0.0.1:0").unwrap();
    let relay = Relay::start(main.local_addr().unwrap()).unwrap();
    let mut open = TcpStream::connect(relay.address()).unwrap();
    open.write_all(b"POST /one HTTP/1.1\r\n").unwrap();
    let (mut there, _) = main.accept().unwrap();
    let patience = Some(Duration::from_millis(200));
    there.set_read_timeout(patience).unwrap();
    let mut asked = [0; 100];
    assert_eq!(there.read(&mut asked).unwrap(), 20);
    relay.hold();
    let mut late = TcpStream::connect(relay.address()).unwrap();
    late.write_all(b"POST /two HTTP/1.1\r\n").unwrap();
    open.write_all(b"the rest").unwrap();
    assert!(there.read(&mut asked).is_err(), "it got there");
    main.set_nonblocking(true).unwrap();
    assert!(main.accept().is_err(), "a new one got there");
    main.set_nonblocking(false).unwrap();
    relay.open();
    there.set_read_timeout(None).unwrap();
    assert_eq!(there.read(&mut asked).unwrap(), 8);
    let (mut there, _) = main.accept().unwrap();
    assert_eq!(there.read(&mut asked).unwrap(), 20);
}

#[test]
fn what_is_held_comes_later() {
    let relay = Relay::start(server()).unwrap();
    relay.hold();
    assert_eq!(ask(&relay, "/log"), (Vec::new(), false));
    let mut stream = TcpStream::connect(relay.address()).unwrap();
    stream.write_all(b"GET /log HTTP/1.1\r\n\r\n").unwrap();
    relay.open();
    let mut answer = [0; 10];
    stream.read_exact(&mut answer).unwrap();
    assert_eq!(answer, ANSWER);
}

#[test]
fn it_says_something_else() {
    let relay = Relay::start(server()).unwrap();
    relay.set([Rule::always("/hello", Does::Says("234", "ABC"))]);
    assert_eq!(ask(&relay, "/hello"), (b"01ABC56789".to_vec(), false));
    assert_eq!(ask(&relay, "/log"), (ANSWER.to_vec(), false));
}

#[test]
fn a_request_gets_there_late() {
    let relay = Relay::start(server()).unwrap();
    relay.set([Rule::once(
        "/assign",
        Does::ComesLate(Duration::from_millis(200)),
    )]);
    let begun = Instant::now();
    assert_eq!(ask(&relay, "/assign"), (ANSWER.to_vec(), false));
    assert!(begun.elapsed() >= Duration::from_millis(200));
}
