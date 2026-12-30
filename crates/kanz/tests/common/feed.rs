//! A stand-in for GitHub on this computer: the list of the releases, and their files.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// What is answered at a path.
#[derive(Clone)]
pub struct Answer {
    pub status: u16,
    pub body: Vec<u8>,
    /// Where it sends the one who asks.
    pub to: Option<String>,
    /// The connection ends in the middle.
    pub is_cut: bool,
}

impl From<Vec<u8>> for Answer {
    fn from(body: Vec<u8>) -> Self {
        Self {
            status: 200,
            body,
            to: None,
            is_cut: false,
        }
    }
}

#[derive(Default)]
struct Has {
    releases: Vec<Value>,
    answers: BTreeMap<String, Answer>,
    asked: Vec<String>,
}

pub struct Feed {
    pub url: String,
    has: Arc<Mutex<Has>>,
}

const LIST: &str = "/repos/timscave/kanz/releases";

fn answer(mut to: TcpStream, has: &Mutex<Has>) -> std::io::Result<()> {
    let mut lines = BufReader::new(to.try_clone()?).lines();
    let first = lines.next().transpose()?.unwrap_or_default();
    while lines
        .next()
        .transpose()?
        .is_some_and(|line| !line.is_empty())
    {}
    let path = first.split(' ').nth(1).unwrap_or_default();
    let path = path.split('?').next().unwrap_or_default().to_owned();
    let answer = {
        let mut has = has.lock().unwrap();
        has.asked.push(path.clone());
        has.answers.get(&path).cloned().unwrap_or_else(|| {
            if path == LIST {
                return json!(has.releases).to_string().into_bytes().into();
            }
            let mut none = Answer::from(Vec::new());
            none.status = 404;
            none
        })
    };
    let location = answer.to.map(|to| format!("location: {to}\r\n"));
    write!(
        to,
        "HTTP/1.1 {} It\r\nconnection: close\r\ncontent-length: {}\r\n{}\r\n",
        answer.status,
        answer.body.len(),
        location.unwrap_or_default(),
    )?;
    let half = answer.body.len() / 2;
    to.write_all(
        &answer.body[..if answer.is_cut {
            half
        } else {
            answer.body.len()
        }],
    )
}

impl Feed {
    pub fn new() -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let has = Arc::new(Mutex::new(Has::default()));
        let theirs = Arc::clone(&has);
        std::thread::spawn(move || {
            for asks in listener.incoming().flatten() {
                // Whoever leaves early is no failure.
                let _ = answer(asks, &theirs);
            }
        });
        Self { url, has }
    }

    /// The path of a file of a release.
    pub fn at(version: &str, name: &str) -> String {
        format!("/timscave/kanz/releases/download/v{version}/{name}")
    }

    pub fn answer(&self, path: &str, answer: impl Into<Answer>) {
        let mut has = self.has.lock().unwrap();
        has.answers.insert(path.to_owned(), answer.into());
    }

    /// The list is this.
    pub fn list(&self, answer: impl Into<Answer>) {
        self.answer(LIST, answer);
    }

    /// A release with the program and the package, both `file`.
    pub fn publish(&self, version: &str, file: &[u8]) {
        let names = [
            format!("kanz-{version}-x86_64"),
            format!("Kanz-{version}-amd64.deb"),
        ];
        let sum: String = Sha256::digest(file)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let sums = names.each_ref().map(|name| format!("{sum}  {name}\n"));
        self.answer(&Self::at(version, "SHA256SUMS"), sums.concat().into_bytes());
        for name in &names {
            self.answer(&Self::at(version, name), file.to_vec());
        }
        let assets = names.iter().map(String::as_str).chain(["SHA256SUMS"]);
        let assets: Vec<_> = assets.map(|name| json!({"name": name})).collect();
        self.has.lock().unwrap().releases.push(json!({
            "tag_name": format!("v{version}"), "draft": false, "prerelease": false, "assets": assets,
        }));
    }

    /// The paths that were asked for, in their order.
    pub fn asked(&self) -> Vec<String> {
        self.has.lock().unwrap().asked.clone()
    }
}
