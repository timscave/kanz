//! A bad network, for the tests of syncing. It stands between a copy and its main server and passes on
//! what they say, until it is told to cut a connection at some byte, to wait, or to drop an answer.
//!
//! It knows nothing of Kanz but the first line of a request, to tell the download from the log. The
//! program `kanz-relay` does the same between two computers.

use std::io::{self, ErrorKind, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

/// What is done with a request, or with what the main server answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Does {
    /// Passes that many bytes of it and closes the connection. With 0 the request gets there and its
    /// answer is lost.
    CutsAfter(u64),
    /// Passes that many bytes of it and then nothing. The connection stays open.
    IsSilentAfter(u64),
    /// Passes each part of it that much later.
    Waits(Duration),
    /// The request gets there that much later.
    ComesLate(Duration),
    /// The request gets nowhere, and nobody is told. The connection stays open.
    Loses,
    /// Passes the second text wherever the first one is, such as another data format in hello. Both are
    /// as long, so nothing else of the answer changes.
    Says(&'static str, &'static str),
    /// Passes that many bytes of the request, its first line and headers too, and closes the connection.
    /// A request that is shorter gets there whole.
    CutsTheRequestAfter(u64),
}

/// What is done with some connections. The first rule that is for a connection counts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    /// It is for those whose first line has this text, such as `/v1/copy/file`. An empty one is in all.
    pub of: String,
    pub does: Does,
    /// For how many of them. The next ones are passed on as they are.
    pub times: usize,
}

impl Rule {
    /// For every connection with this text, from now on.
    pub fn always(of: &str, does: Does) -> Self {
        Self {
            of: of.to_owned(),
            does,
            times: usize::MAX,
        }
    }

    /// For the next one.
    pub fn once(of: &str, does: Does) -> Self {
        Self {
            times: 1,
            ..Self::always(of, does)
        }
    }
}

/// A connection that came through.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Passed {
    /// `GET /v1/copy/file HTTP/1.1`.
    pub line: String,
    /// How many bytes of the answer were passed on.
    pub answered: u64,
}

struct Shared {
    to: SocketAddr,
    rules: Vec<Rule>,
    is_closed: bool,
    /// Whether what is said waits.
    is_held: bool,
    passed: Vec<Passed>,
    /// Both ends of each connection that is open.
    open: Vec<(usize, TcpStream, TcpStream)>,
}

/// The relay, for as long as this is there.
pub struct Relay {
    at: SocketAddr,
    shared: Arc<Mutex<Shared>>,
}

fn held(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The most that is read of a request before its first line ends.
const LINE: usize = 16 * 1024;

impl Relay {
    /// At any port of this computer that is free.
    pub fn start(to: SocketAddr) -> io::Result<Self> {
        Self::start_at((([127, 0, 0, 1]), 0).into(), to)
    }

    pub fn start_at(at: SocketAddr, to: SocketAddr) -> io::Result<Self> {
        let listener = TcpListener::bind(at)?;
        let at = listener.local_addr()?;
        let shared = Arc::new(Mutex::new(Shared {
            to,
            rules: Vec::new(),
            is_closed: false,
            is_held: false,
            passed: Vec::new(),
            open: Vec::new(),
        }));
        // It ends with the process when nobody comes any more, and lets nobody in once it was dropped.
        let weak = Arc::downgrade(&shared);
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Some(shared) = weak.upgrade() else { return };
                match stream {
                    Ok(stream) if !held(&shared).is_closed => {
                        thread::spawn(move || pass(&shared, stream));
                    }
                    // Nobody is there.
                    Ok(_) | Err(_) => {}
                }
            }
        });
        Ok(Self { at, shared })
    }

    pub fn address(&self) -> SocketAddr {
        self.at
    }

    /// Passes on to another address from now on, such as the one of a server that was started again.
    pub fn leads_to(&self, to: SocketAddr) {
        held(&self.shared).to = to;
    }

    /// Takes the place of every rule before.
    pub fn set(&self, rules: impl IntoIterator<Item = Rule>) {
        held(&self.shared).rules = rules.into_iter().collect();
    }

    /// One more, for what those before are not for.
    pub fn add(&self, rule: Rule) {
        held(&self.shared).rules.push(rule);
    }

    /// Ends what is open, and lets nobody in until [`Self::open`].
    pub fn close(&self) {
        held(&self.shared).is_closed = true;
        self.cut();
    }

    /// Passes on nothing that either of them says until [`Self::open`], and tells nobody: a network that
    /// is gone, or a computer that sleeps. Then everything goes on.
    pub fn hold(&self) {
        held(&self.shared).is_held = true;
    }

    /// Lets everyone in again, and passes on what waited.
    pub fn open(&self) {
        let mut shared = held(&self.shared);
        (shared.is_closed, shared.is_held) = (false, false);
    }

    /// Ends what is open. The next one gets in.
    pub fn cut(&self) {
        for (_, one, other) in held(&self.shared).open.drain(..) {
            end(&one, &other);
        }
    }

    /// Every connection that came through, in the order they came.
    pub fn passed(&self) -> Vec<Passed> {
        held(&self.shared).passed.clone()
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.close();
        // The one that waits for the next connection finds out that nobody has this any more.
        let _ = TcpStream::connect_timeout(&self.at, Duration::from_millis(100));
    }
}

fn end(one: &TcpStream, other: &TcpStream) {
    let _ = one.shutdown(Shutdown::Both);
    let _ = other.shutdown(Shutdown::Both);
}

/// Reads until the first line has ended. Answers with all that came by then, and the line.
fn first_line(stream: &mut TcpStream) -> io::Result<(Vec<u8>, String)> {
    let mut came = Vec::new();
    let mut part = [0; 4096];
    loop {
        if let Some(end) = came.iter().position(|one| *one == b'\n') {
            let line = String::from_utf8_lossy(&came[..end]).trim_end().to_owned();
            return Ok((came, line));
        }
        let bytes = stream.read(&mut part)?;
        if bytes == 0 || came.len() > LINE {
            return Err(ErrorKind::UnexpectedEof.into());
        }
        came.extend_from_slice(&part[..bytes]);
    }
}

fn take(rules: &mut [Rule], line: &str) -> Option<Does> {
    let rule = rules
        .iter_mut()
        .find(|rule| rule.times > 0 && line.contains(&rule.of))?;
    rule.times = rule.times.saturating_sub(1);
    Some(rule.does)
}

/// Waits while nothing is passed on.
fn wait(shared: &Mutex<Shared>) {
    while held(shared).is_held {
        thread::sleep(Duration::from_millis(5));
    }
}

/// Passes on what the copy says, from the first part of it, and `most` bytes in all.
fn ask(
    shared: &Mutex<Shared>,
    asked: &[u8],
    most: u64,
    client: &mut TcpStream,
    server: &mut TcpStream,
) -> io::Result<()> {
    let mut left = most;
    let mut pass = |part: &[u8], server: &mut TcpStream| {
        let passes = usize::try_from(left).unwrap_or(usize::MAX).min(part.len());
        left -= passes as u64;
        server.write_all(&part[..passes])?;
        Ok::<_, io::Error>(left == 0)
    };
    let mut is_cut = pass(asked, server)?;
    let mut part = [0; 16 * 1024];
    while !is_cut {
        let bytes = client.read(&mut part)?;
        wait(shared);
        if bytes == 0 {
            return server.shutdown(Shutdown::Write);
        }
        is_cut = pass(&part[..bytes], server)?;
    }
    end(client, server);
    Ok(())
}

/// One connection, from its first line to its end.
fn pass(shared: &Arc<Mutex<Shared>>, mut client: TcpStream) {
    let Ok((asked, line)) = first_line(&mut client) else {
        return;
    };
    let (to, does, number) = {
        let mut shared = held(shared);
        let does = take(&mut shared.rules, &line);
        if does == Some(Does::Loses) {
            drop(shared);
            // It ends when whoever asked has had enough.
            let _ = io::copy(&mut client, &mut io::sink());
            return;
        }
        shared.passed.push(Passed { line, answered: 0 });
        (shared.to, does, shared.passed.len() - 1)
    };
    if let Some(Does::ComesLate(long)) = does {
        thread::sleep(long);
    }
    wait(shared);
    let connected = TcpStream::connect_timeout(&to, Duration::from_secs(5));
    let Ok(mut server) = connected else { return };
    let clones = client
        .try_clone()
        .and_then(|client| Ok((client, server.try_clone()?)));
    let Ok((client_too, server_too)) = clones else {
        return;
    };
    {
        let mut shared = held(shared);
        if shared.is_closed {
            return;
        }
        shared.open.push((number, client_too, server_too));
    }
    let _ = (client.set_nodelay(true), server.set_nodelay(true));
    let most = match does {
        Some(Does::CutsTheRequestAfter(bytes)) => bytes,
        _ => u64::MAX,
    };
    let clones = client
        .try_clone()
        .and_then(|client| Ok((client, server.try_clone()?)));
    if let Ok((mut from, mut to)) = clones {
        // What is asked goes on by itself, and ends with the connection.
        let shared_too = Arc::clone(shared);
        thread::spawn(move || ask(&shared_too, &asked, most, &mut from, &mut to));
        let _ = answer(shared, number, does, &mut server, &mut client);
    }
    end(&client, &server);
    held(shared).open.retain(|(one, _, _)| *one != number);
}

/// Writes a text in the place of another one of that length.
fn say(part: &mut [u8], what: &str, instead: &str) {
    assert_eq!(what.len(), instead.len(), "{what} and {instead}");
    for at in 0..part.len() {
        if part[at..].starts_with(what.as_bytes()) {
            part[at..at + what.len()].copy_from_slice(instead.as_bytes());
        }
    }
}

/// Passes on what the main server says.
fn answer(
    shared: &Mutex<Shared>,
    number: usize,
    does: Option<Does>,
    server: &mut TcpStream,
    client: &mut TcpStream,
) -> io::Result<()> {
    let mut left = match does {
        Some(Does::CutsAfter(bytes) | Does::IsSilentAfter(bytes)) => bytes,
        Some(
            Does::Waits(_)
            | Does::ComesLate(_)
            | Does::Loses
            | Does::Says(..)
            | Does::CutsTheRequestAfter(_),
        )
        | None => u64::MAX,
    };
    let mut part = [0; 16 * 1024];
    loop {
        let bytes = server.read(&mut part)?;
        if bytes == 0 {
            return Ok(());
        }
        if let Some(Does::Waits(long)) = does {
            thread::sleep(long);
        }
        if let Some(Does::Says(what, instead)) = does {
            say(&mut part[..bytes], what, instead);
        }
        wait(shared);
        let passes = usize::try_from(left).unwrap_or(usize::MAX).min(bytes);
        client.write_all(&part[..passes])?;
        left -= passes as u64;
        held(shared).passed[number].answered += passes as u64;
        if left == 0 {
            if let Some(Does::CutsAfter(_)) = does {
                return Ok(());
            }
            // What is read is not passed on. It ends when one of them closes it, or `cut` does.
            io::copy(server, &mut io::sink())?;
            return Ok(());
        }
    }
}
