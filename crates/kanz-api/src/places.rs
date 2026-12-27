//! The places for what the devices have in work.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use kanz_core::Id;
use kanz_ops::{Code, Problem};

/// How much the devices may have in work at once. A connection that ends does not end what it asked
/// for, so the connections do not hold that. The threads that do it are shared with this computer's
/// own listener, and there are 512.
const WORK: usize = 16;
/// How much of it one device may have, so that it leaves some for the others.
const OF_A_DEVICE: usize = 8;

/// How many places each device has.
#[derive(Default)]
pub(crate) struct Places(Mutex<HashMap<Id, usize>>);

/// One of them, until it is dropped.
pub(crate) struct Place {
    places: Arc<Places>,
    device: Id,
}

impl Places {
    fn with<T>(&self, run: impl FnOnce(&mut HashMap<Id, usize>) -> T) -> T {
        run(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// A place for the work of one request. Without one the request is refused, and nothing of it
    /// waits here.
    pub(crate) fn take(self: &Arc<Self>, device: Id) -> Result<Place, Problem> {
        let is_free = self.with(|taken| {
            let all: usize = taken.values().sum();
            let own = taken.get(&device).copied().unwrap_or(0);
            let is_free = all < WORK && own < OF_A_DEVICE;
            if is_free {
                taken.insert(device, own + 1);
            }
            is_free
        });
        if !is_free {
            let problem = Problem::new(Code::Busy, "Your devices ask for too much at once.");
            return Err(problem.next("Nothing was done. Try again in a moment."));
        }
        Ok(Place {
            places: Arc::clone(self),
            device,
        })
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        self.places.with(|taken| {
            if let Some(own) = taken.get_mut(&self.device) {
                *own -= 1;
                if *own == 0 {
                    taken.remove(&self.device);
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_device_leaves_room_for_another_and_each_place_comes_back() {
        let places = Arc::<Places>::default();
        let fill = |device| {
            let all = std::iter::from_fn(|| places.take(device).ok());
            all.collect::<Vec<_>>()
        };
        let mut first = fill(1);
        assert_eq!(first.len(), OF_A_DEVICE);
        let second = fill(2);
        assert_eq!(second.len(), WORK - OF_A_DEVICE);
        assert_eq!(places.take(3).err().unwrap().code, Code::Busy);
        // One that comes back is for whoever asks next.
        first.pop();
        let third = places.take(3).unwrap();
        assert!(places.take(1).is_err());
        drop(third);
        assert!(places.take(2).is_err(), "it has all it may have");
        assert!(places.take(1).is_ok());
        drop((first, second));
        places.with(|taken| assert!(taken.is_empty(), "nothing is kept of who has none"));
    }
}
