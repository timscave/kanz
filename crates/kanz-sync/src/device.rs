//! The file that `kanz devices add` writes on the main server: the only way that an address and a token
//! come to a machine.

use std::fs::OpenOptions;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use kanz_commands::is_device_token;
use kanz_ops::Problem;
use kanz_store::MainServer;
use rustix::fs::OFlags;
use serde::Deserialize;

use crate::address::Address;

/// The most that is read of a file somebody named.
const MOST: u64 = 64 * 1024;

#[derive(Deserialize)]
struct Written {
    /// `device`.
    kanz: String,
    address: String,
    token: String,
}

fn look(path: &Path) -> Option<(Address, MainServer)> {
    // A path that depends on where the server was started is no path.
    let path = Some(path).filter(|path| path.is_absolute())?;
    // Opening one that is no file, such as a pipe, does not wait for its other end.
    let flags = OFlags::NONBLOCK | OFlags::NOCTTY;
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(i32::try_from(flags.bits()).ok()?)
        .open(path)
        .ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut text = Vec::new();
    file.take(MOST + 1).read_to_end(&mut text).ok()?;
    if text.len() as u64 > MOST {
        return None;
    }
    let written: Written = serde_json::from_slice(&text).ok()?;
    let address = Address::read(&written.address)?;
    let is_one = written.kanz == "device" && is_device_token(&written.token);
    is_one.then(|| {
        let main = MainServer {
            address: address.to_string(),
            token: written.token,
        };
        (address, main)
    })
}

/// Reads the file of a device. Whatever is wrong with it gets one and the same refusal, which says
/// nothing of what is in it: who asks could be made to name any file of this computer.
pub(crate) fn read(path: &str) -> Result<(Address, MainServer), Problem> {
    look(Path::new(path)).ok_or_else(|| {
        Problem::refused("This is not a file that `kanz devices add` made.")
            .next("Choose the one it made on the main server.")
    })
}

#[cfg(test)]
mod tests {
    use kanz_commands::new_device_token;

    use super::*;

    #[test]
    fn every_other_file_gets_the_same_refusal() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("laptop.kanz");
        let name = file.to_str().unwrap();
        let token = new_device_token();
        let made = |kanz: &str, address: &str, token: &str| {
            format!(
                "{{\"kanz\":\"{kanz}\",\"name\":\"Laptop\",\"address\":\"{address}\",\"token\":\"{token}\"}}\n"
            )
        };
        std::fs::write(&file, made("device", "http://100.64.0.10:4765", &token)).unwrap();
        let (address, main) = read(name).unwrap();
        assert_eq!(address.to_string(), "http://100.64.0.10:4765");
        assert_eq!(main.address, "http://100.64.0.10:4765");
        assert_eq!(main.token, token);

        let mut said = std::collections::HashSet::new();
        let mut refused = |path: &str| {
            let problem = read(path).unwrap_err();
            said.insert((problem.message, problem.next));
        };
        let mut long = made("device", "http://100.64.0.10:4765", &token);
        long.push_str(&" ".repeat(64 * 1024));
        for wrong in [
            String::new(),
            "root:x:0:0".to_owned(),
            "[]".to_owned(),
            made("app", "http://100.64.0.10:4765", &token),
            made("device", "http://8.8.8.8:4765", &token),
            made("device", "http://100.64.0.10:4765/a", &token),
            made("device", "http://100.64.0.10:4765", "a password"),
            long,
        ] {
            std::fs::write(&file, wrong).unwrap();
            refused(name);
        }
        refused("");
        refused("laptop.kanz");
        refused("/dev/zero");
        refused(folder.path().to_str().unwrap());
        refused(folder.path().join("nothing").to_str().unwrap());
        let pipe = folder.path().join("pipe");
        rustix::fs::mknodat(
            rustix::fs::CWD,
            &pipe,
            rustix::fs::FileType::Fifo,
            rustix::fs::Mode::RUSR | rustix::fs::Mode::WUSR,
            0,
        )
        .unwrap();
        refused(pipe.to_str().unwrap());
        assert_eq!(said.len(), 1, "{said:?}");
    }
}
