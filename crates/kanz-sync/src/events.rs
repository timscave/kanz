//! The log as it comes in: server-sent events, one line at a time. Each byte is read once, wherever
//! the network cut the text.

use kanz_store::Logged;

/// The most that one event may have. A change that touches every record of a budget is far below.
const MOST: usize = 64 << 20;

/// Something the main server said in its log.
#[derive(Debug)]
pub(crate) enum Said {
    Change(Box<Logged>),
    /// The next change cannot be read there.
    Damaged,
}

/// What one part of the log had.
#[derive(Debug, Default)]
pub(crate) struct Heard {
    pub(crate) said: Vec<Said>,
    /// Whether anything in it was whole: an event, or a beat. A part of a change is none, however large:
    /// the next log begins with that change again.
    pub(crate) is_whole: bool,
}

impl Heard {
    /// What the next part had too.
    pub(crate) fn add(&mut self, more: Self) {
        self.said.extend(more.said);
        self.is_whole |= more.is_whole;
    }
}

/// This is no log of Kanz.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct NotALog;

#[derive(Default)]
pub(crate) struct Events {
    /// The line that has not ended yet.
    line: Vec<u8>,
    name: Option<Name>,
    data: Option<Vec<u8>>,
}

#[derive(Clone, Copy)]
enum Name {
    Change,
    Damaged,
    /// Of a later version. It is left out.
    Other,
}

impl Events {
    /// Reads what came, and gives each event that ended with it.
    pub(crate) fn read(&mut self, mut bytes: &[u8]) -> Result<Heard, NotALog> {
        let mut heard = Heard::default();
        while let Some(end) = bytes.iter().position(|one| *one == b'\n') {
            self.add(&bytes[..end])?;
            bytes = &bytes[end + 1..];
            let mut line = std::mem::take(&mut self.line);
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            heard.is_whole |= line.first() == Some(&b':');
            let said = self.end_of(line)?;
            heard.is_whole |= said.is_some();
            heard.said.extend(said);
        }
        self.add(bytes)?;
        Ok(heard)
    }

    fn add(&mut self, bytes: &[u8]) -> Result<(), NotALog> {
        let kept = self.data.as_ref().map_or(0, Vec::len) + self.line.len();
        if kept + bytes.len() > MOST {
            return Err(NotALog);
        }
        self.line.extend_from_slice(bytes);
        Ok(())
    }

    fn end_of(&mut self, mut line: Vec<u8>) -> Result<Option<Said>, NotALog> {
        if line.is_empty() {
            let (name, data) = (self.name.take(), self.data.take());
            return match (name, data) {
                (Some(Name::Change), Some(data)) => {
                    let logged = serde_json::from_slice(&data).map_err(|_| NotALog)?;
                    Ok(Some(Said::Change(Box::new(logged))))
                }
                (Some(Name::Damaged), Some(_)) => Ok(Some(Said::Damaged)),
                _ => Ok(None),
            };
        }
        // A comment, such as a beat.
        if line[0] == b':' {
            return Ok(None);
        }
        let colon = line.iter().position(|one| *one == b':').ok_or(NotALog)?;
        let begins = colon + 1 + usize::from(line.get(colon + 1) == Some(&b' '));
        match &line[..colon] {
            b"event" => {
                self.name = Some(match &line[begins..] {
                    b"change" => Name::Change,
                    b"damaged" => Name::Damaged,
                    _ => Name::Other,
                });
            }
            // It is one line, always.
            b"data" if self.data.is_none() => {
                line.drain(..begins);
                self.data = Some(line);
            }
            b"data" => return Err(NotALog),
            // `id` says the version, which the data has too.
            _ => {}
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHANGE: &str = r#"{"version":850,"stamp":"e07a","kind":"do","at":1797325920,"made_at":null,"made_on":null,"record":null,"effect":null,"key":null,"request":null,"input":null,"format":null,"change":{"id":848,"operation":"assign","area":"budget","door":"app","did":"Assigned 300.00 to Groceries","reason":null,"automatic":false},"rows":[]}"#;

    fn versions(said: &[Said]) -> Vec<Option<u64>> {
        said.iter()
            .map(|one| match one {
                Said::Change(logged) => Some(logged.version),
                Said::Damaged => None,
            })
            .collect()
    }

    /// The network may cut a text anywhere.
    #[test]
    fn an_event_is_read_wherever_it_was_cut() {
        let text = format!(
            ": beat\n\nevent: change\nid: 850\ndata: {CHANGE}\n\n: beat\n\nevent: later\ndata: 1\n\n\
             event: damaged\r\ndata: {{}}\r\n\r\n"
        );
        for cut in 0..=text.len() {
            let mut events = Events::default();
            let (first, rest) = text.as_bytes().split_at(cut);
            let mut said = events.read(first).unwrap().said;
            said.extend(events.read(rest).unwrap().said);
            assert_eq!(versions(&said), [Some(850), None], "cut at {cut}");
        }
    }

    #[test]
    fn what_did_not_end_is_no_event() {
        let mut events = Events::default();
        let begun = format!("event: change\ndata: {CHANGE}\n");
        let heard = events.read(begun.as_bytes()).unwrap();
        assert_eq!(versions(&heard.said), []);
        assert!(!heard.is_whole);
        assert!(events.read(b"\n").unwrap().is_whole);
        assert!(!events.read(b"\n: be").unwrap().is_whole);
        assert!(events.read(b"at\n").unwrap().is_whole, "a beat");
        assert!(!events.read(b"\n").unwrap().is_whole);
    }

    #[test]
    fn what_is_no_log_is_not_read_on() {
        for wrong in [
            "<html>\n",
            "event: change\ndata: {}\n\n",
            "event: change\ndata: {\ndata: }\n\n",
        ] {
            let mut events = Events::default();
            assert_eq!(
                events.read(wrong.as_bytes()).err(),
                Some(NotALog),
                "{wrong}"
            );
        }
        let mut events = Events::default();
        let long = vec![b'a'; 1 << 20];
        let read = (0..65).try_for_each(|_| events.read(&long).map(drop));
        assert_eq!(read, Err(NotALog));
    }
}
