//! Goes through runs, a few beside each other, and makes one that fails as short as it can be.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, Once};
use std::time::{Duration, Instant};

use tokio::time::sleep;

use crate::broken::Without;
use crate::ledger::Failure;
use crate::net::Reached;
use crate::steps::Step;
use crate::unknown;
use crate::world::World;

thread_local! {
    /// What went wrong on this thread, wherever it was caught.
    static PANICS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Has every panic noted and none printed. A task that ends in one says so to nobody.
fn notes_the_panics() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |panic| {
            if std::thread::current().name() == Some("three") {
                PANICS.with_borrow_mut(|all| all.push(panic.to_string()));
            } else {
                before(panic);
            }
        }));
    });
}

/// More time than all steps of a run take together, on the clock of the runtime. It goes on while
/// everybody waits, so this is over in a moment.
const LONGEST_RUN: Duration = Duration::from_secs(3 * 3600);

/// So many runs with `KANZ_LONG`.
pub const LONG: u64 = 10_000;

/// What is the same for all steps of a run.
#[derive(Clone, Copy, Debug, Default)]
pub struct How {
    /// The rule that is left out.
    pub without: Option<Without>,
    /// One copy, and the dice for what goes first there. Otherwise there are two, and each thing goes on
    /// as far as it can before the next one does.
    pub order: Option<u64>,
}

impl How {
    pub fn in_any_order(seed: u64) -> Self {
        Self {
            without: crate::broken::without(),
            order: Some(seed),
        }
    }
}

pub struct Ran {
    pub failure: Option<Failure>,
    pub trace: Vec<String>,
    pub reached: Reached,
    /// What was not held, and why.
    unknown: BTreeMap<String, u32>,
    writes: u32,
}

fn run(steps: &[Step], how: How) -> Ran {
    PANICS.take();
    unknown::taken();
    kanz_store::leave_out(how.without.and_then(Without::of_the_product));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .start_paused(true)
        .build()
        .unwrap();
    let kept = RefCell::new(None);
    let ended = catch_unwind(AssertUnwindSafe(|| {
        runtime.block_on(async {
            let mut world = World::new(steps, how).await;
            kept.replace(Some(world.net.clone()));
            let net = world.net.clone();
            let ended = tokio::select! {
                biased;
                () = net.is_too_much() => Err(Failure::of("it ends", "it goes round and round")),
                () = sleep(LONGEST_RUN) => {
                    let what = format!("the steps are not over after {LONGEST_RUN:?}");
                    Err(Failure::of("nobody waits for ever", what))
                }
                ended = world.goes(steps) => ended,
            };
            (ended, world.writes)
        })
    }));
    drop(runtime);
    kanz_store::at_each_step(None);
    kanz_store::leave_out(None);
    if let Some(net) = &*kept.borrow() {
        net.is_over();
    }
    let (ended, writes) = ended.unwrap_or((Ok(()), 0));
    let panics = PANICS.take();
    let failure = match panics.first() {
        Some(panic) => Some(Failure::of("nothing panics", panic.clone())),
        None => ended.err(),
    };
    let net = kept.into_inner();
    Ran {
        failure,
        trace: net.as_ref().map_or(Vec::new(), |net| net.trace()),
        reached: net.map_or(Reached::default(), |net| net.reached()),
        unknown: unknown::taken(),
        writes,
    }
}

/// Leaves steps out for as long as the rest fails by the same rule, and then makes plainer what is left.
fn shortest(steps: &[Step], how: How, rule: &str) -> Vec<Step> {
    let fails = |steps: &[Step]| {
        let failure = run(steps, how).failure;
        failure.is_some_and(|one| one.rule == rule)
    };
    let mut steps = steps.to_vec();
    loop {
        let before = steps.clone();
        let mut size = steps.len().div_ceil(2);
        while size > 0 {
            let mut at = 0;
            while at < steps.len() {
                let mut without = steps.clone();
                without.drain(at..(at + size).min(steps.len()));
                if fails(&without) {
                    steps = without;
                } else {
                    at += size;
                }
            }
            size /= 2;
        }
        for at in 0..steps.len() {
            // Each is made from the one before, so this comes to an end.
            while let Some(with) = steps[at].plainer().into_iter().find_map(|plainer| {
                let mut with = steps.clone();
                with[at] = plainer;
                fails(&with).then_some(with)
            }) {
                steps = with;
            }
        }
        if steps == before {
            return steps;
        }
    }
}

/// Goes through a run on a thread of its own.
pub fn alone(steps: Vec<Step>, how: How) -> Ran {
    notes_the_panics();
    let one = std::thread::Builder::new().name("three".to_owned());
    one.spawn(move || run(&steps, how)).unwrap().join().unwrap()
}

/// What all runs have reached.
#[derive(Default)]
pub struct All {
    /// How many there were. No new one begins after five that failed.
    pub runs: u64,
    pub reached: Reached,
    /// What was not held, and why.
    pub unknown: BTreeMap<String, u32>,
    writes: u64,
    failures: Vec<String>,
}

fn adds<K: Ord + Clone>(to: &mut BTreeMap<K, u32>, more: &BTreeMap<K, u32>) {
    for (key, many) in more {
        *to.entry(key.clone()).or_default() += many;
    }
}

/// What went wrong, and all that it takes to go through it again.
fn says(seed: u64, steps: &[Step], how: How, failure: &Failure, trace: &[String]) -> String {
    let mut text = format!("seed {seed}: {}\n  {}\n", failure.rule, failure.what);
    for step in steps {
        text.push_str(&format!("    Step::{step:?},\n"));
    }
    if let Some(order) = how.order {
        text.push_str(&format!(
            "  These steps with `How::in_any_order({order})`. The runtime wakes several who wait for one \
             thing in an order of its own, so if it goes another way then, this is what happened:\n"
        ));
        for line in trace {
            text.push_str(&format!("  {line}\n"));
        }
    }
    text
}

pub fn number(name: &str) -> Option<u64> {
    let value = std::env::var(name).ok()?;
    Some(
        value
            .parse()
            .unwrap_or_else(|_| panic!("{name} is no number: {value}")),
    )
}

/// Does something for each seed, a few beside each other.
fn beside(seeds: Range<u64>, work: impl Fn(u64) + Sync) {
    let next = AtomicU64::new(seeds.start);
    let some = || {
        loop {
            let seed = next.fetch_add(1, Ordering::Relaxed);
            if seed >= seeds.end {
                return;
            }
            work(seed);
        }
    };
    let threads = std::thread::available_parallelism().map_or(2, |many| many.get().div_ceil(2));
    std::thread::scope(|scope| {
        for _ in 0..threads {
            let one = std::thread::Builder::new().name("three".to_owned());
            one.spawn_scoped(scope, some).unwrap();
        }
    });
}

/// The steps of a seed, and how they go.
type Makes<'a> = &'a (dyn Fn(u64) -> (Vec<Step>, How) + Sync);

/// Goes through so many runs as the variables say or else `usual`, says what they came to, and fails when
/// one did. Nothing when it was only one.
pub fn many(usual: u64, makes: Makes<'_>) -> Option<All> {
    notes_the_panics();
    if let Some(seed) = number("KANZ_SEED") {
        let (steps, how) = makes(seed);
        if let Some(failure) = alone(steps, how).failure {
            panic!("{}: {}", failure.rule, failure.what);
        }
        return None;
    }
    let is_long = std::env::var_os("KANZ_LONG").is_some();
    let runs = number("KANZ_RUNS").unwrap_or(if is_long { LONG } else { usual });
    let first = number("KANZ_FIRST").unwrap_or(0);
    let begun = Instant::now();
    let all = Mutex::new(All::default());
    let only_counts = std::env::var_os("KANZ_COUNT").is_some();
    beside(first..first + runs, |seed| {
        if all.lock().unwrap().failures.len() >= 5 && !only_counts {
            return;
        }
        let (steps, how) = makes(seed);
        let ran = run(&steps, how);
        let failed = ran.failure.map(|failure| {
            if only_counts {
                // Nobody can tell from its number what panicked in a long run.
                return match failure.rule {
                    "nothing panics" => format!("seed {seed}: {}: {}", failure.rule, failure.what),
                    rule => format!("seed {seed}: {rule}"),
                };
            }
            let short = shortest(&steps, how, failure.rule);
            let again = run(&short, how);
            let text = match again.failure {
                Some(failure) => says(seed, &short, how, &failure, &again.trace),
                None => says(seed, &steps, how, &failure, &ran.trace),
            };
            println!("{text}");
            text
        });
        let mut all = all.lock().unwrap();
        all.runs += 1;
        all.writes += u64::from(ran.writes);
        adds(&mut all.reached.moves, &ran.reached.moves);
        adds(&mut all.reached.faults, &ran.reached.faults);
        adds(&mut all.reached.cut_at, &ran.reached.cut_at);
        adds(&mut all.reached.reasons, &ran.reached.reasons);
        adds(&mut all.reached.meets, &ran.reached.meets);
        adds(&mut all.reached.judged, &ran.reached.judged);
        adds(&mut all.reached.done, &ran.reached.done);
        adds(&mut all.reached.told, &ran.reached.told);
        adds(&mut all.unknown, &ran.unknown);
        all.reached.connections += ran.reached.connections;
        all.failures.extend(failed);
    });
    let all = all.into_inner().unwrap();
    let reached = &all.reached;
    let events = reached.moves.values().map(|many| u64::from(*many));
    println!(
        "{} runs in {:.1} s: {} writes, {} connections, {} events",
        all.runs,
        begun.elapsed().as_secs_f32(),
        all.writes,
        reached.connections,
        events.sum::<u64>(),
    );
    let more = reached.faults.iter().chain(&reached.cut_at);
    for (what, many) in more.chain(&reached.reasons) {
        println!("{many:>8} {what}");
    }
    for (what, many) in &reached.done {
        println!("{many:>8} {what}");
    }
    for (what, many) in &reached.told {
        println!("{many:>8} {what}");
    }
    for (what, many) in &reached.meets {
        println!("{many:>8} at the same time: {what}");
    }
    for (what, many) in &reached.judged {
        println!("{many:>8} looked at, and so: {what}");
    }
    for (what, many) in &all.unknown {
        println!("{many:>8} not held: {what}");
    }
    assert!(all.failures.is_empty(), "\n{}", all.failures.join("\n"));
    Some(all)
}

/// Where the runs of the same steps go apart, for each seed where they do. Each goes twice, or once more
/// than `KANZ_GOES` says.
pub fn apart(seeds: Range<u64>, makes: Makes<'_>) -> Vec<String> {
    notes_the_panics();
    let all = Mutex::new(Vec::new());
    beside(seeds, |seed| {
        let (steps, how) = makes(seed);
        let goes = number("KANZ_GOES").unwrap_or(1);
        let first = run(&steps, how).trace;
        let others = (0..goes).map(|_| run(&steps, how).trace);
        let others: Vec<_> = others.filter(|other| *other != first).collect();
        let Some(second) = others.first() else {
            return;
        };
        let longest = first.len().max(second.len());
        let at = (0..longest).find(|at| first.get(*at) != second.get(*at));
        let at = at.unwrap_or(longest);
        let around = |all: &[String]| {
            let end = (at + 3).min(all.len());
            all[at.saturating_sub(4).min(end)..end].join("\n")
        };
        let (first, second) = (around(&first), around(second));
        let many = others.len();
        let what = format!(
            "seed {seed}, line {at}, {many} of {goes} times:\n{first}\nand then\n{second}\n"
        );
        all.lock().unwrap().push(what);
    });
    all.into_inner().unwrap()
}
