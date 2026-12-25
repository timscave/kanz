//! The connections at the network address, and which one makes room for another.
//!
//! A connection is a stranger's until a device has shown its token on it. There is room for a number
//! of strangers. One more takes the place of another stranger and is never refused itself, since it
//! may be a device that comes back. No stranger takes the place of a device.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap};
use std::net::IpAddr;

use kanz_core::Id;
use tokio::sync::oneshot;

/// The most connections of each sort.
struct Room {
    /// The strangers from one address.
    from_one: usize,
    /// All strangers.
    strangers: usize,
    /// Those of one device. Even one that does harm must leave room for the command that revokes it.
    of_a_device: usize,
}

const ROOM: Room = Room {
    from_one: 64,
    strangers: 256,
    of_a_device: 64,
};

struct One {
    from: IpAddr,
    device: Option<Id>,
    /// It has shown a wrong token, or none, so it goes before those that said nothing yet.
    refused: bool,
    /// The connection is closed when this is dropped.
    _open: oneshot::Sender<()>,
}

/// What is known of a connection when a device shows its token on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shown {
    /// It is the device's from now on, and is closed when that one is revoked.
    First,
    /// It was the device's already.
    Before,
    /// It was closed: the device was revoked, or it made room for another. What came by it counts no
    /// more.
    Gone,
}

pub(crate) struct Connections {
    room: Room,
    next: u64,
    /// By number, so the oldest is the first.
    open: BTreeMap<u64, One>,
}

impl Default for Connections {
    fn default() -> Self {
        Self {
            room: ROOM,
            next: 0,
            open: BTreeMap::new(),
        }
    }
}

impl Connections {
    /// Its number, and what ends when it has to be closed.
    pub(crate) fn enter(&mut self, from: IpAddr) -> (u64, oneshot::Receiver<()>) {
        let mut strangers: HashMap<IpAddr, usize> = HashMap::new();
        for one in self.open.values().filter(|one| one.device.is_none()) {
            *strangers.entry(one.from).or_default() += 1;
        }
        let of = |from: &IpAddr| strangers.get(from).copied().unwrap_or(0);
        if of(&from) >= self.room.from_one {
            self.close_one(|one| (one.device.is_none() && one.from == from).then_some(0));
        } else if strangers.values().sum::<usize>() >= self.room.strangers {
            // Whoever has most of them gives way.
            self.close_one(|one| one.device.is_none().then(|| of(&one.from)));
        }
        let (open, closed) = oneshot::channel();
        let number = self.next;
        self.next += 1;
        self.open.insert(
            number,
            One {
                from,
                device: None,
                refused: false,
                _open: open,
            },
        );
        (number, closed)
    }

    /// Closes the one with the highest rank. Of several, one that was refused, and then the oldest.
    fn close_one(&mut self, rank: impl Fn(&One) -> Option<usize>) {
        let first = self
            .open
            .iter()
            .filter_map(|(number, one)| Some((rank(one)?, one.refused, Reverse(*number))))
            .max();
        if let Some((_, _, Reverse(number))) = first {
            self.open.remove(&number);
        }
    }

    pub(crate) fn leave(&mut self, number: u64) {
        self.open.remove(&number);
    }

    /// A device has shown its token on it.
    pub(crate) fn is_of(&mut self, number: u64, device: Id) -> Shown {
        let Some(one) = self.open.get_mut(&number) else {
            return Shown::Gone;
        };
        if one.device == Some(device) {
            return Shown::Before;
        }
        one.device = Some(device);
        let of_it = |one: &One| one.device == Some(device);
        if self.open.values().filter(|one| of_it(one)).count() > self.room.of_a_device {
            self.close_one(|one| of_it(one).then_some(0));
        }
        Shown::First
    }

    pub(crate) fn refused(&mut self, number: u64) {
        if let Some(one) = self.open.get_mut(&number) {
            one.refused = true;
        }
    }

    pub(crate) fn is_a_strangers(&self, number: u64) -> bool {
        (self.open.get(&number)).is_none_or(|one| one.device.is_none())
    }

    /// Closes everything a device has open.
    pub(crate) fn cut(&mut self, device: Id) {
        self.open.retain(|_, one| one.device != Some(device));
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn address(last: u8) -> IpAddr {
        IpAddr::from([10, 0, 0, last])
    }

    struct Seen {
        number: u64,
        closed: oneshot::Receiver<()>,
    }

    impl Seen {
        fn is_open(&mut self) -> bool {
            self.closed.try_recv() == Err(oneshot::error::TryRecvError::Empty)
        }
    }

    /// One that is open, where it is from and the device it is of.
    type Open = (Seen, u8, Option<Id>);

    fn enter(connections: &mut Connections, from: IpAddr) -> Seen {
        let (number, closed) = connections.enter(from);
        Seen { number, closed }
    }

    #[test]
    fn the_newest_always_has_room_and_those_that_were_refused_go_first() {
        let mut connections = Connections::default();
        let mut silent: Vec<_> = (0..ROOM.from_one - 1)
            .map(|_| enter(&mut connections, address(1)))
            .collect();
        let mut wrong = enter(&mut connections, address(1));
        connections.refused(wrong.number);
        let mut another = enter(&mut connections, address(1));
        assert!(!wrong.is_open());
        assert!(another.is_open() && silent.iter_mut().all(Seen::is_open));
        // Then the oldest.
        let mut last = enter(&mut connections, address(1));
        assert!(last.is_open() && another.is_open());
        assert!(!silent[0].is_open() && silent[1].is_open());
    }

    #[test]
    fn whoever_holds_most_gives_way_when_there_is_no_room() {
        let mut connections = Connections::default();
        let mut lone = enter(&mut connections, address(255));
        let mut greedy = Vec::new();
        for from in 0..40 {
            for _ in 0..ROOM.from_one {
                greedy.push(enter(&mut connections, address(from)));
            }
        }
        assert!(lone.is_open(), "it has one, and the others have many");
        let open = greedy.iter_mut().map(Seen::is_open).filter(|open| *open);
        assert_eq!(open.count(), ROOM.strangers - 1);
    }

    #[test]
    fn of_as_many_addresses_the_oldest_gives_way() {
        let mut connections = Connections::default();
        let from = |number: usize| IpAddr::from([10, 0, 1, u8::try_from(number).unwrap()]);
        let mut all: Vec<_> = (0..ROOM.strangers)
            .map(|number| enter(&mut connections, from(number)))
            .collect();
        for number in 0..10 {
            all.push(enter(&mut connections, address(number)));
            let open: Vec<_> = all.iter_mut().map(Seen::is_open).collect();
            let gone = usize::from(number) + 1;
            assert!(open[..gone].iter().all(|open| !open) && open[gone..].iter().all(|open| *open));
        }
    }

    #[derive(Clone, Copy, Debug)]
    enum Step {
        Enter(u8),
        Leave(usize),
        Refused(usize),
        Device(usize, Id),
        Cut(Id),
    }

    fn step() -> impl Strategy<Value = Step> {
        // Few addresses and devices, so that they meet.
        prop_oneof![
            8 => (0..9_u8).prop_map(Step::Enter),
            1 => any::<usize>().prop_map(Step::Leave),
            2 => any::<usize>().prop_map(Step::Refused),
            4 => (any::<usize>(), 1..4_i64).prop_map(|(at, device)| Step::Device(at, device)),
            1 => (1..4_i64).prop_map(Step::Cut),
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]

        #[test]
        fn no_stranger_ever_closes_a_device(steps in prop::collection::vec(step(), 1..200)) {
            // Little room, so that it is often full.
            let mut connections = Connections {
                room: Room { from_one: 4, strangers: 12, of_a_device: 5 },
                ..Connections::default()
            };
            let mut open: Vec<Open> = Vec::new();
            for step in steps {
                let picked = |at: usize| (!open.is_empty()).then(|| at % open.len());
                match step {
                    Step::Enter(from) => {
                        let mut seen = enter(&mut connections, address(from));
                        prop_assert!(seen.is_open(), "the newest is never refused");
                        open.retain_mut(|(one, _, device)| {
                            let stays = one.is_open();
                            assert!(stays || device.is_none(), "a stranger closed a device");
                            stays
                        });
                        open.push((seen, from, None));
                    }
                    Step::Leave(at) => {
                        if let Some(at) = picked(at) {
                            connections.leave(open.swap_remove(at).0.number);
                        }
                    }
                    Step::Refused(at) => {
                        if let Some(at) = picked(at) {
                            connections.refused(open[at].0.number);
                        }
                    }
                    Step::Device(at, device) => {
                        if let Some(at) = picked(at) {
                            let shown = connections.is_of(open[at].0.number, device);
                            let first = open[at].2 != Some(device);
                            prop_assert_eq!(shown, if first { Shown::First } else { Shown::Before });
                            open[at].2 = Some(device);
                            open.retain_mut(|(one, _, of)| {
                                let stays = one.is_open();
                                assert!(stays || *of == Some(device), "it closed another's");
                                stays
                            });
                        }
                    }
                    Step::Cut(device) => {
                        connections.cut(device);
                        open.retain_mut(|(one, _, of)| {
                            assert_eq!(one.is_open(), *of != Some(device));
                            if !one.is_open() {
                                // Something that it sent is still on its way in.
                                assert_eq!(connections.is_of(one.number, device), Shown::Gone);
                            }
                            one.is_open()
                        });
                    }
                }
                prop_assert_eq!(connections.open.len(), open.len());
                let count = |of: &dyn Fn(&Open) -> bool| {
                    open.iter().filter(|one| of(one)).count()
                };
                prop_assert!(count(&|(_, _, device)| device.is_none()) <= 12);
                for from in 0..9 {
                    let strangers = count(&|(_, of, device)| device.is_none() && *of == from);
                    prop_assert!(strangers <= 4);
                }
                for device in 1..4 {
                    prop_assert!(count(&|(_, _, of)| *of == Some(device)) <= 5);
                }
            }
        }
    }
}
