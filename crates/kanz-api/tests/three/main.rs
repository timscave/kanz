//! A main server and two copies in one process, with a connection that breaks, and what has to be so
//! once all is well again: "Tests" in `docs/architecture/sync.md`. A run is made from a number and goes
//! the same way each time. One that fails is made as short as it can be, and printed.
//!
//! | Variable | What it does |
//! |---|---|
//! | `KANZ_RUNS=500` | So many runs in place of 200 |
//! | `KANZ_LONG=1` | 10 000 runs |
//! | `KANZ_SEED=17` | Only this one, with all that happened in it |
//! | `KANZ_FIRST=5000` | Begins with this one |
//! | `KANZ_WITHOUT=Key` | Leaves a rule out, one of `broken::Without`, and so has to fail |

#![cfg(debug_assertions)]

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, Once};
use std::time::Instant;

mod already;
mod broken;
#[path = "../../../kanz-commands/tests/lifecycles/inputs.rs"]
#[allow(dead_code)]
mod inputs;
mod kept;
mod ledger;
mod machine;
mod moves;
mod net;
mod steps;
mod stories;
mod world;

use broken::Without;
use ledger::Failure;
use net::Reached;
use steps::{Step, steps};
use world::World;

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

/// So many runs with `KANZ_LONG`.
const LONG: u64 = 10_000;

struct Ran {
    failure: Option<Failure>,
    trace: Vec<String>,
    reached: Reached,
    writes: u32,
}

fn run(steps: &[Step], without: Option<Without>) -> Ran {
    PANICS.take();
    kanz_store::leave_out(without.and_then(Without::of_the_product));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .start_paused(true)
        .build()
        .unwrap();
    let kept = RefCell::new(None);
    let ended = catch_unwind(AssertUnwindSafe(|| {
        runtime.block_on(async {
            let mut world = World::new(steps, without).await;
            kept.replace(Some(world.net.clone()));
            let net = world.net.clone();
            let ended = tokio::select! {
                biased;
                () = net.is_too_much() => Err(Failure::of("it ends", "it goes round and round")),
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
        writes,
    }
}

/// Leaves steps out for as long as the rest fails by the same rule, and then makes plainer what is left.
fn shortest(steps: &[Step], without: Option<Without>, rule: &str) -> Vec<Step> {
    let fails = |steps: &[Step]| {
        let failure = run(steps, without).failure;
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

/// What all runs have reached.
#[derive(Default)]
struct All {
    reached: Reached,
    writes: u64,
    failures: Vec<String>,
}

fn adds<K: Ord + Clone>(to: &mut BTreeMap<K, u32>, more: &BTreeMap<K, u32>) {
    for (key, many) in more {
        *to.entry(key.clone()).or_default() += many;
    }
}

fn says(seed: u64, steps: &[Step], failure: &Failure) -> String {
    let mut text = format!("seed {seed}: {}\n  {}\n", failure.rule, failure.what);
    for step in steps {
        text.push_str(&format!("    Step::{step:?},\n"));
    }
    text
}

fn number(name: &str) -> Option<u64> {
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

#[test]
fn three_servers_have_the_same_in_the_end() {
    notes_the_panics();
    if let Some(seed) = number("KANZ_SEED") {
        let one = std::thread::Builder::new().name("three".to_owned());
        let ran = one
            .spawn(move || run(&steps(seed), broken::without()))
            .unwrap()
            .join()
            .unwrap();
        if let Some(failure) = ran.failure {
            panic!("{}: {}", failure.rule, failure.what);
        }
        return;
    }
    let is_long = std::env::var_os("KANZ_LONG").is_some();
    let runs = number("KANZ_RUNS").unwrap_or(if is_long { LONG } else { 200 });
    let first = number("KANZ_FIRST").unwrap_or(0);
    let without = broken::without();
    let begun = Instant::now();
    let all = Mutex::new(All::default());
    beside(first..first + runs, |seed| {
        if all.lock().unwrap().failures.len() >= 5 {
            return;
        }
        let steps = steps(seed);
        let ran = run(&steps, without);
        let failed = ran.failure.map(|failure| {
            let short = shortest(&steps, without, failure.rule);
            let failure = run(&short, without).failure.unwrap_or(failure);
            let text = says(seed, &short, &failure);
            println!("{text}");
            text
        });
        let mut all = all.lock().unwrap();
        all.writes += u64::from(ran.writes);
        adds(&mut all.reached.moves, &ran.reached.moves);
        adds(&mut all.reached.faults, &ran.reached.faults);
        adds(&mut all.reached.cut_at, &ran.reached.cut_at);
        adds(&mut all.reached.reasons, &ran.reached.reasons);
        all.reached.connections += ran.reached.connections;
        all.failures.extend(failed);
    });
    let all = all.into_inner().unwrap();
    println!(
        "{runs} runs in {:.1} s: {} writes, {} connections, {} events",
        begun.elapsed().as_secs_f32(),
        all.writes,
        all.reached.connections,
        all.reached
            .moves
            .values()
            .map(|many| u64::from(*many))
            .sum::<u64>(),
    );
    let count = moves::count(&all.reached.moves);
    print!("{}", count.text);
    let reached = &all.reached;
    let more = reached.faults.iter().chain(&reached.cut_at);
    for (what, many) in more.chain(&reached.reasons) {
        println!("{many:>8} {what}");
    }
    assert!(all.failures.is_empty(), "\n{}", all.failures.join("\n"));
    assert!(count.wrong.is_empty(), "no such move: {:?}", count.wrong);
    // Some are rare, so only many runs come to all of them.
    if runs >= LONG {
        assert!(count.missing.is_empty(), "never: {:?}", count.missing);
    }
}

/// Where two runs of the same steps go apart.
fn apart(seed: u64) -> Option<String> {
    let steps = steps(seed);
    let (first, second) = (run(&steps, None).trace, run(&steps, None).trace);
    let longest = first.len().max(second.len());
    let at = (0..longest).find(|at| first.get(*at) != second.get(*at))?;
    let around = |all: &[String]| all[at.saturating_sub(4)..(at + 3).min(all.len())].join("\n");
    let (first, second) = (around(&first), around(&second));
    Some(format!(
        "seed {seed}, line {at}:\n{first}\nand then\n{second}\n"
    ))
}

/// Without this a seed would say nothing.
#[test]
fn a_run_goes_the_same_way_each_time() {
    notes_the_panics();
    let runs = number("KANZ_RUNS").unwrap_or(20);
    let all = Mutex::new(Vec::new());
    beside(0..runs, |seed| {
        if let Some(what) = apart(seed) {
            all.lock().unwrap().push(what);
        }
    });
    let all = all.into_inner().unwrap();
    assert!(
        all.is_empty(),
        "{} of {runs} do not\n{}",
        all.len(),
        all.join("\n")
    );
}
