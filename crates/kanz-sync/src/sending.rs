//! The changes of a copy on their way to the main server. **One at a time** (R16, R47): a change is
//! checked, queued and sent, and the next one has its turn once the log has brought it, or once it was
//! refused. So two that are made at once see each other.
//!
//! What is in the queue is on the disk, and none of it is lost here. A caller that cannot be told what
//! became of its change is told that it is queued.
//!
//! While the main server is away an `offline.db` is served, and changes are made there without this. Here
//! it is made for the first of them, and left once all of them are sent (R46, R48).

use std::collections::VecDeque;
use std::future::pending;
use std::time::Duration;

use kanz_commands::queue::{Asked, Begun, Found, Main, Next, ThatDay, ToSend, is_of_the_machine};
use kanz_commands::sync::Sending;
use kanz_commands::{Clock, Commands};
use kanz_core::{Date, Id};
use kanz_ops::{Code, Problem};
use kanz_store::step;
use tokio::sync::oneshot;
use tokio::time::{Instant, sleep_until};

use crate::Server;
use crate::client::{Reply, SILENCE, Trouble};
use crate::follower::{Follower, Later, SOON, There, event_of, of_here};
use crate::states::{Event, State};

/// How long after a failure of the main server a change is sent again.
const AGAIN: Duration = Duration::from_secs(1);
/// After so many it counts as refused (R17).
const FAULTS: u8 = 3;
/// How long the log may take to bring what the main server says it has. It sends a beat meanwhile, so
/// it is there, and may have much to read before.
const BRINGS: Duration = Duration::from_secs(10);

/// What came of a write, for its caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wrote {
    /// The row with this number is over, and says what became of the change.
    Over(Id),
    /// It is in the queue, and nobody knows more yet.
    Queued(Id),
    /// Nothing was done with it here. The answer is in the budget already, it is to be made on the
    /// `offline.db` that is served now, or this machine is no copy any more. Begin again.
    Again,
}

type Answer = oneshot::Sender<Result<Wrote, Problem>>;

/// A write that somebody asks for.
pub(crate) struct Writer {
    pub(crate) asked: Asked,
    /// Its row, when it was sent before and is in the queue.
    pub(crate) found: Option<Id>,
    pub(crate) answer: Answer,
}

/// What a change on its way waits for.
enum Step {
    /// For the log, to have all that the main server has. Then it is sent, or sent again.
    Turn,
    Reply(Later<Result<Reply, Trouble>>),
    /// The main server failed. It is sent again then.
    Fault(Instant),
    /// The log has to bring it, or something later than the version it was sent with.
    Log {
        past: Option<u64>,
        until: Instant,
    },
}

impl Writer {
    /// Whether it can be one that somebody sent before, and nobody knew of a row for it (R13).
    fn may_have_a_row(&self) -> bool {
        self.found.is_none() && self.asked.input["idempotency_key"].is_string()
    }
}

/// The change that has its turn.
struct OnItsWay {
    id: Id,
    /// What its caller sent, when it is a new one.
    asked: Option<Asked>,
    callers: Vec<Answer>,
    step: Step,
    /// What the log has it by, and the version it was sent with. Nothing before it was sent.
    sent: Option<(String, u64)>,
    /// Since when nothing was heard about it.
    since: Instant,
    /// How many times it got no answer since.
    lost: u32,
    faults: u8,
}

impl OnItsWay {
    fn new(id: Id, asked: Option<Asked>, callers: Vec<Answer>) -> Self {
        Self {
            id,
            asked,
            callers,
            step: Step::Turn,
            sent: None,
            since: Instant::now(),
            lost: 0,
            faults: 0,
        }
    }

    /// Whether somebody still waits for the answer. A client that gave up does not.
    fn somebody_waits(&self) -> bool {
        self.callers.iter().any(|one| !one.is_closed())
    }

    fn was_heard(&mut self) {
        self.since = Instant::now();
        self.lost = 0;
    }
}

/// What came of the change on its way.
pub(crate) enum Heard {
    Reply(Result<Reply, Trouble>),
    /// It is time to send it again.
    Again,
    /// The log did not bring what it should have.
    Late,
}

/// The writes of this machine.
#[derive(Default)]
pub(crate) struct Writes {
    turn: VecDeque<Writer>,
    on_its_way: Option<OnItsWay>,
    /// How many of the queue were sent since it is being sent, and how many it had.
    sent: u32,
    of: u32,
}

impl Writes {
    /// Which one of the queue is sent now. Nothing while there is none that waited.
    pub(crate) fn sending(&self) -> Option<Sending> {
        let is_sent = self.on_its_way.is_some() && self.of > 0;
        is_sent.then_some(Sending {
            number: self.sent + 1,
            of: self.of,
        })
    }

    /// Nothing that was asked of the main server is waited for any more.
    pub(crate) fn give_up(&mut self) {
        if let Some(one) = &mut self.on_its_way {
            one.step = Step::Turn;
        }
    }
}

/// Waits for what the change on its way waits for. It can be given up and waited for again.
pub(crate) async fn heard(writes: &mut Writes) -> Heard {
    match writes.on_its_way.as_mut().map(|one| &mut one.step) {
        None | Some(Step::Turn) => pending().await,
        Some(Step::Reply(reply)) => Heard::Reply(reply.await),
        Some(Step::Fault(at)) => {
            sleep_until(*at).await;
            Heard::Again
        }
        Some(Step::Log { until, .. }) => {
            sleep_until(*until).await;
            Heard::Late
        }
    }
}

/// The main server, with what it has for a clock now. Hello said it a while ago.
fn as_of_now(there: &There, clock: &Clock) -> Main {
    let since = there.said.ago(clock.slept()).as_secs();
    Main {
        joined: there.joined.clone(),
        day: later(
            ThatDay {
                at: there.hello.at,
                today: there.hello.today,
            },
            i64::try_from(since).unwrap_or(0),
            |at| clock.date(at),
        ),
    }
}

/// What a clock says so many seconds later. Its day begins when the day begins here: `date` is that of a
/// moment on this computer. The day itself is another one there when the zone is.
fn later(then: ThatDay, seconds: i64, date: impl Fn(i64) -> Date) -> ThatDay {
    let at = then.at.saturating_add(seconds);
    let days = date(at).days_since_epoch() - date(then.at).days_since_epoch();
    ThatDay {
        at,
        today: then.today.plus_days(days).unwrap_or(then.today),
    }
}

impl<S: Server> Follower<S> {
    /// Somebody asks for a write.
    pub(crate) async fn asked(&mut self, mut writer: Writer) {
        if self.writes.on_its_way.is_some() && writer.may_have_a_row() {
            // Its first try may have got one since somebody looked. What else there is of it is found
            // when it has its turn.
            let asked = writer.asked.clone();
            let found = self.server.run(move |commands| commands.find(&asked));
            if let Ok(Some(Found::Queued(id))) = found.await {
                writer.found = Some(id);
            }
        }
        if let Some(one) = &mut self.writes.on_its_way
            && writer.found == Some(one.id)
        {
            // R13: it gets the answer of the first one, at the same time. That one may have given up.
            one.callers.push(writer.answer);
        } else {
            self.writes.turn.push_back(writer);
        }
    }

    /// Starts what has its turn. Nothing is waited for but this machine.
    pub(crate) async fn send_next(&mut self) {
        loop {
            if self.is_unknown {
                // It looks again in a moment.
                return;
            }
            if self.machine.state() == Some(State::Connected) && self.server.is_offline() {
                // However it came to that, only `syncing` sends what it shows and leaves it (R48).
                self.raise(Event::Ahead).await;
            }
            match self.machine.state() {
                None => {
                    // What was queued was made here, or set aside.
                    self.over(Wrote::Over);
                    for one in self.writes.turn.drain(..) {
                        let _ = one.answer.send(Ok(Wrote::Again));
                    }
                    return;
                }
                Some(State::Offline | State::NeedsAttention(_)) => {
                    self.work_alone().await;
                    return;
                }
                Some(State::Connected | State::Syncing) => {}
            }
            if !self.is_open() {
                return;
            }
            let has_its_turn =
                (self.writes.on_its_way.as_ref()).map(|one| matches!(one.step, Step::Turn));
            match has_its_turn {
                Some(true) => self.send().await,
                Some(false) => return,
                None if self.machine.state() == Some(State::Syncing) => {
                    self.next_of_the_queue().await;
                }
                None => match self.writes.turn.pop_front() {
                    Some(writer) => self.begin_with(writer).await,
                    None => return,
                },
            }
        }
    }

    /// The first change that the main server does not have. When there is none the copy is up to date.
    async fn next_of_the_queue(&mut self) {
        let waiting = self.server.run(|commands| commands.waiting()).await;
        let waiting = match waiting {
            Ok(waiting) => waiting,
            Err(problem) => {
                self.raise(of_here(&problem)).await;
                return;
            }
        };
        // It is one less, or one was made meanwhile.
        self.told = None;
        if let Some(first) = waiting.first() {
            let left = u32::try_from(waiting.len()).unwrap_or(u32::MAX);
            self.writes.of = self.writes.sent.saturating_add(left);
            self.writes.on_its_way = Some(OnItsWay::new(*first, None, Vec::new()));
            return;
        }
        (self.writes.sent, self.writes.of) = (0, 0);
        if !self.server.is_offline() {
            self.is_done().await;
            return;
        }
        self.raise(Event::Empty).await;
        // The queue is looked at again after this (R48). It stays when something came in meanwhile.
        if let Err(problem) = self.server.come_back().await {
            self.raise(of_here(&problem)).await;
        }
    }

    /// Checks a new change and puts it into the queue. It is refused, or on its way.
    async fn begin_with(&mut self, writer: Writer) {
        if writer.answer.is_closed() {
            // Whoever asked gave up, and nothing was done yet.
            return;
        }
        if let Some(id) = writer.found {
            // What waited is sent before this has its turn, so it is known what became of it.
            let is_there = self
                .server
                .run(move |commands| commands.is_in_the_queue(id));
            match is_there.await {
                Ok(true) => {
                    let _ = writer.answer.send(Ok(Wrote::Over(id)));
                    return;
                }
                // It was refused a moment ago, and its caller told so. This is a new change.
                Ok(false) => {}
                Err(problem) => {
                    let _ = writer.answer.send(Err(problem));
                    return;
                }
            }
        }
        self.raise(Event::Write).await;
        let clock = self.server.clock();
        let main = self.there.as_ref().map(|there| as_of_now(there, clock));
        let asked = writer.asked.clone();
        let found = self
            .server
            .run(move |commands| commands.begin(&asked, main.as_ref()));
        match found.await {
            Ok(None) => {
                // R54: it follows another one by now, or none. The change has its turn there.
                self.writes.turn.push_front(writer);
                self.begin_anew().await;
            }
            Ok(Some(Begun::Found(Found::Answered(_)))) => {
                drop(writer.answer.send(Ok(Wrote::Again)));
            }
            Ok(Some(Begun::Found(Found::Queued(id)))) => {
                self.has_a_row(id, writer).await;
            }
            Ok(Some(Begun::Sends(id, change))) => {
                self.has_a_row(id, writer).await;
                self.goes(*change);
            }
            Err(problem) if is_of_the_machine(&problem) => {
                let event = self.failed_here(&problem).await;
                // With a key it is never taken twice, whatever was written before that. So it waits for
                // the budget that comes.
                if event == Event::Gap && writer.may_have_a_row() {
                    self.writes.turn.push_front(writer);
                } else {
                    let _ = writer.answer.send(Err(problem));
                }
                self.raise(event).await;
            }
            Err(problem) => drop(writer.answer.send(Err(problem))),
        }
    }

    /// A change with a caller has its turn, and this is its row.
    async fn has_a_row(&mut self, id: Id, writer: Writer) {
        let mut callers = vec![writer.answer];
        callers.extend(self.others_for(id).await);
        self.writes.on_its_way = Some(OnItsWay::new(id, Some(writer.asked), callers));
    }

    /// Those who wait for their turn with the change that has got this row. They asked before there was
    /// one, and get the answer of the first one, at the same time (R13).
    async fn others_for(&mut self, id: Id) -> Vec<Answer> {
        let of = |writer: &Writer| writer.may_have_a_row().then(|| writer.asked.clone());
        let all: Vec<_> = self.writes.turn.iter().map(of).collect();
        if all.iter().all(Option::is_none) {
            return Vec::new();
        }
        let is_it = move |commands: &Commands, asked: Option<Asked>| {
            let found = asked.and_then(|asked| commands.find(&asked).ok().flatten());
            matches!(found, Some(Found::Queued(same)) if same == id)
        };
        let found = self
            .server
            .run(move |commands| Ok(all.into_iter().map(|one| is_it(commands, one)).collect()));
        // Without an answer they keep their turn, and it is looked for again before they are refused.
        let found: Vec<bool> = found.await.unwrap_or_default();
        let mut found = found.into_iter();
        let mut others = Vec::new();
        for writer in std::mem::take(&mut self.writes.turn) {
            if found.next() == Some(true) {
                others.push(writer.answer);
            } else {
                self.writes.turn.push_back(writer);
            }
        }
        others
    }

    /// Compares the change on its way with the budget as it is now, and sends it.
    async fn send(&mut self) {
        let (Some(one), Some(there)) = (&mut self.writes.on_its_way, &self.there) else {
            return;
        };
        let id = one.id;
        // A caller that is gone would never hear of a refusal. It is compared like one that waited.
        let asked = one.asked.clone().filter(|_| one.somebody_waits());
        let main = as_of_now(there, self.server.clock());
        let next = self
            .server
            .run(move |commands| commands.next(id, asked.as_ref(), Some(&main)));
        match next.await {
            Ok(Next::Over) => self.over(Wrote::Over),
            Ok(Next::Another) => self.begin_anew().await,
            Ok(Next::Send(change)) => self.goes(*change),
            Err(problem) if is_of_the_machine(&problem) => {
                let event = self.failed_here(&problem).await;
                self.raise(event).await;
            }
            Err(problem) => self.is_refused(problem).await,
        }
    }

    /// Sends the change on its way. It is `sent` on the disk (R12).
    fn goes(&mut self, change: ToSend) {
        let (Some(one), Some(there)) = (&mut self.writes.on_its_way, &self.there) else {
            return;
        };
        if one.sent.is_none() {
            one.was_heard();
        }
        one.sent = Some((change.key.clone(), change.based_on));
        let (client, says) = (there.client.clone(), there.says());
        one.step = Step::Reply(Box::pin(async move { client.change(&says, change).await }));
    }

    /// What was heard of the change on its way.
    pub(crate) async fn heard_of(&mut self, heard: Heard) {
        let reply = match heard {
            Heard::Reply(reply) => reply,
            Heard::Again => {
                self.writes.give_up();
                return;
            }
            Heard::Late => {
                self.raise(Event::Silent).await;
                return;
            }
        };
        let version = self.there.as_ref().map_or(0, There::version_here);
        let Some(one) = &mut self.writes.on_its_way else {
            return;
        };
        one.step = Step::Turn;
        if reply.is_ok() {
            one.was_heard();
        }
        let log = |past| Step::Log {
            past,
            until: Instant::now() + BRINGS,
        };
        match reply {
            Ok(Reply::Saved) => {
                step("the answer came");
                one.step = log(None);
                self.raise(Event::Saved).await;
            }
            Ok(Reply::Stale) => {
                // The log may have brought what it did not know of already (R17).
                let past = one.sent.as_ref().map_or(0, |(_, based_on)| *based_on);
                if version <= past {
                    one.step = log(Some(past));
                }
                self.raise(Event::Stale).await;
            }
            Ok(Reply::Fault(problem)) => {
                one.faults += 1;
                if one.faults < FAULTS {
                    one.step = Step::Fault(Instant::now() + AGAIN);
                    self.raise(Event::Fault).await;
                } else {
                    self.raise(Event::Fault).await;
                    self.is_refused(*problem).await;
                }
            }
            Ok(Reply::Refused(problem)) => {
                self.raise(Event::Refused).await;
                self.is_refused(*problem).await;
            }
            Err(Trouble::Silent) => {
                let wait = if one.lost == 0 { Duration::ZERO } else { SOON };
                one.lost += 1;
                if one.since.elapsed() >= SILENCE {
                    self.raise(Event::Silent).await;
                } else {
                    // Hello says what it is, and the log what became of it.
                    self.greet_again(wait);
                }
            }
            Err(trouble) => self.raise(event_of(trouble)).await,
        }
    }

    /// The change on its way is refused. Its caller is told so, and the row goes. When nobody waits it
    /// is set aside (R31).
    async fn is_refused(&mut self, problem: Problem) {
        let Some(one) = &self.writes.on_its_way else {
            return;
        };
        let (id, waits) = (one.id, one.somebody_waits());
        let told = problem.clone();
        let refused = self
            .server
            .run(move |commands| commands.was_refused(id, &told, waits));
        match refused.await {
            // The log was first: it is saved.
            Ok(false) => self.over(Wrote::Over),
            Ok(true) => self.tell_the_callers(|_| Err(problem.clone())),
            // The row stays, so nobody can say that it is over. It is sent again.
            Err(problem) => self.raise(of_here(&problem)).await,
        }
    }

    /// The log brought changes, and they are in the budget here.
    pub(crate) fn brought(&mut self, keys: &[String]) {
        let version = self.there.as_ref().map_or(0, There::version_here);
        let Some(one) = &mut self.writes.on_its_way else {
            return;
        };
        let is_here = |(key, _): &(String, u64)| keys.contains(key);
        if one.sent.as_ref().is_some_and(is_here) {
            self.over(Wrote::Over);
        } else if let Step::Log {
            past: Some(past), ..
        } = one.step
            && version > past
        {
            one.step = Step::Turn;
        }
    }

    /// The change on its way is not looked after any more: it is over, or stays in the queue.
    fn over(&mut self, how: impl Fn(Id) -> Wrote) {
        self.tell_the_callers(|id| Ok(how(id)));
    }

    fn tell_the_callers(&mut self, answer: impl Fn(Id) -> Result<Wrote, Problem>) {
        if let Some(one) = self.writes.on_its_way.take() {
            if self.writes.of > 0 {
                self.writes.sent += 1;
            }
            for caller in one.callers {
                let _ = caller.send(answer(one.id));
            }
        }
    }

    /// Nothing goes to the main server now. An `offline.db` shows what waits, and what has its turn is made
    /// there (R46). When there can be none, what is in the queue is safe all the same, and the rest is
    /// refused.
    async fn work_alone(&mut self) {
        (self.writes.sent, self.writes.of) = (0, 0);
        // Whoever gave up needs nothing here.
        (self.writes.turn).retain(|one| !one.answer.is_closed());
        let has_a_turn = !self.is_held_back() && !self.writes.turn.is_empty();
        let made = if has_a_turn {
            self.raise(Event::Write).await;
            self.server.go_offline().await
        } else if self.writes.on_its_way.is_some() || self.may_lack {
            self.server.show_what_waits().await
        } else {
            return;
        };
        self.over(Wrote::Queued);
        match made {
            Ok(is_new) => {
                if has_a_turn {
                    for one in self.writes.turn.drain(..) {
                        let _ = one.answer.send(Ok(Wrote::Again));
                    }
                }
                if is_new {
                    self.raise(Event::Able).await;
                }
            }
            Err(problem) => {
                if has_a_turn {
                    self.end_the_turns(&problem);
                }
                self.could_be_made(Err(problem)).await;
            }
        }
        // After the next try, and not before: each of these events sets the time of that one.
        self.may_lack = false;
    }

    /// A person hears of it when no `offline.db` can be made because of this machine.
    pub(crate) async fn could_be_made(&mut self, made: Result<(), Problem>) {
        let Err(problem) = made else {
            return;
        };
        // It can be `kanz.db` that is lost. Without a budget nothing else is told: somebody may still write to
        // the file. And while the next one is on its way here, that does not begin again.
        let has_no_budget = problem.code == Code::NoBudget;
        let may_be_told = match problem.code {
            Code::DiskFull | Code::Internal => true,
            Code::NoBudget => !self.is_lost || self.machine.state() != Some(State::Syncing),
            _ => false,
        };
        if may_be_told {
            let event = self.failed_here(&problem).await;
            if event == Event::Gap || !has_no_budget {
                self.raise(event).await;
            }
        }
    }

    /// Nobody can say what this machine is. What is on its way stays in the queue.
    pub(crate) fn cannot_say(&mut self, problem: &Problem) {
        self.over(Wrote::Queued);
        self.end_the_turns(problem);
    }

    fn end_the_turns(&mut self, problem: &Problem) {
        for one in self.writes.turn.drain(..) {
            let queued = one.found.map(Wrote::Queued);
            let _ = one.answer.send(queued.ok_or_else(|| problem.clone()));
        }
    }

    /// The server stops. What is on its way stays in the queue, and goes on with the next start.
    pub(crate) fn stops(&mut self) {
        self.over(Wrote::Queued);
        let problem = Problem::refused("Kanz stops, so nothing was changed.")
            .next("Make the change again once it runs.");
        self.end_the_turns(&problem);
    }
}

#[cfg(test)]
mod tests {
    use jiff::tz::TimeZone;

    use super::*;

    /// R19: the day of the main server and its moment are of one clock.
    #[test]
    fn the_day_of_the_main_server_begins_at_midnight() {
        let clock = Clock::fixed(TimeZone::UTC, 0);
        let day = |day| Date::new(2026, 12, day).unwrap();
        // Hello was at 23:30.
        let then = ThatDay {
            at: 1_797_377_400,
            today: day(15),
        };
        assert_eq!(clock.date(then.at), day(15));
        let after = |seconds| later(then, seconds, |at| clock.date(at));
        for (seconds, today) in [
            (0, 15),
            (29 * 60, 15),
            (30 * 60, 16),
            (24 * 3600, 16),
            (25 * 3600, 17),
        ] {
            let expected = ThatDay {
                at: then.at + seconds,
                today: day(today),
            };
            assert_eq!(after(seconds), expected);
        }
        // It is the next day there already.
        let further = ThatDay {
            today: day(16),
            ..then
        };
        assert_eq!(later(further, 3600, |at| clock.date(at)).today, day(17));
    }
}
