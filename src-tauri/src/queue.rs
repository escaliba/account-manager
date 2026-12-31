use std::collections::HashSet;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use serde::Serialize;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tokio::sync::watch;
use tokio::time::{Instant, timeout_at};

use crate::error::{Error, Result};
use crate::target::Target;

const RETRIES: [Duration; 4] = [
    Duration::from_secs(3),
    Duration::from_secs(6),
    Duration::from_secs(12),
    Duration::from_secs(25),
];
const LONGEST_WAIT: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Waiting,
    Launching,
    Limited,
    Done,
    Failed,
    Stopped,
}

impl State {
    pub fn name(self) -> &'static str {
        match self {
            Self::Waiting => "waits for its launch",
            Self::Launching => "is launching",
            Self::Limited => "is rate limited, trying again",
            Self::Done => "launched",
            Self::Failed => "failed to launch:",
            Self::Stopped => "launch cancelled",
        }
    }
}

#[derive(Clone, Serialize)]
pub struct Progress {
    pub user_id: u64,
    pub state: State,
    pub message: Option<String>,
}

pub type Launch = Pin<Box<dyn Future<Output = Result<Option<String>>> + Send>>;
type Report = Arc<dyn Fn(Progress) + Send + Sync>;
type Pending = Arc<Mutex<HashSet<u64>>>;

struct Job {
    user_id: u64,
    target: Target,
    round: u64,
}

pub struct Queue {
    jobs: UnboundedSender<Job>,
    round: watch::Sender<u64>,
    pending: Pending,
    report: Report,
}

impl Queue {
    pub fn new(
        gap: impl Fn() -> Duration + Send + 'static,
        launch: impl Fn(u64, Target) -> Launch + Send + 'static,
        report: impl Fn(Progress) + Send + Sync + 'static,
    ) -> (Self, impl Future<Output = ()> + Send) {
        let (jobs, mut inbox) = unbounded_channel::<Job>();
        let (round, mut rounds) = watch::channel(0);
        let report: Report = Arc::new(report);
        let queue = Self {
            jobs,
            round,
            pending: Pending::default(),
            report: report.clone(),
        };
        let pending = queue.pending.clone();
        let worker = async move {
            let mut next = Instant::now();
            while let Some(job) = inbox.recv().await {
                let say = |state, message| {
                    report(Progress {
                        user_id: job.user_id,
                        state,
                        message,
                    });
                };
                let mut waits = RETRIES.into_iter();
                let outcome = loop {
                    let stop = rounds.wait_for(|round| *round != job.round);
                    if timeout_at(next, stop).await.is_ok() {
                        break None;
                    }
                    say(State::Launching, None);
                    let outcome = launch(job.user_id, job.target.clone()).await;
                    next = Instant::now() + gap();
                    let Err(Error::RateLimited(after)) = outcome else {
                        break Some(outcome);
                    };
                    let Some(wait) = waits.next() else {
                        break Some(outcome);
                    };
                    next = Instant::now() + after.unwrap_or(wait).min(LONGEST_WAIT);
                    say(State::Limited, None);
                };
                forget(&pending, job.user_id);
                match outcome {
                    None => say(State::Stopped, None),
                    Some(Ok(note)) => say(State::Done, note),
                    Some(Err(error)) => say(State::Failed, Some(error.to_string())),
                }
            }
        };
        (queue, worker)
    }

    pub fn add(&self, user_ids: &[u64], target: &Target) {
        let round = *self.round.borrow();
        for &user_id in user_ids {
            let mut pending = self.pending.lock().unwrap_or_else(PoisonError::into_inner);
            if !pending.insert(user_id) {
                continue;
            }
            drop(pending);
            (self.report)(Progress {
                user_id,
                state: State::Waiting,
                message: None,
            });
            let _ = self.jobs.send(Job {
                user_id,
                target: target.clone(),
                round,
            });
        }
    }

    pub fn has(&self, user_id: u64) -> bool {
        self.pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(&user_id)
    }

    pub fn stop(&self) {
        self.round.send_modify(|round| *round += 1);
    }
}

fn forget(pending: &Pending, user_id: u64) {
    pending
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(&user_id);
}

#[cfg(test)]
mod tests {
    use super::*;
    use State::*;
    use tokio::time::sleep;

    type Log = Arc<Mutex<Vec<(u64, State, u64)>>>;

    fn start(
        gap: u64,
        launch: impl Fn(u64, u32) -> Result<Option<String>> + Send + 'static,
    ) -> (Queue, Log) {
        let log = Log::default();
        let began = Instant::now();
        let seen = log.clone();
        let mut tries = std::collections::HashMap::<u64, u32>::new();
        let tries = {
            tries.clear();
            Mutex::new(tries)
        };
        let (queue, worker) = Queue::new(
            move || Duration::from_secs(gap),
            move |user_id, _| {
                let mut tries = tries.lock().unwrap();
                let count = tries.entry(user_id).or_default();
                *count += 1;
                let outcome = launch(user_id, *count);
                Box::pin(async move { outcome })
            },
            move |progress| {
                let at = began.elapsed().as_secs();
                let entry = (progress.user_id, progress.state, at);
                seen.lock().unwrap().push(entry);
            },
        );
        tokio::spawn(worker);
        (queue, log)
    }

    fn ended(log: &Log) -> Vec<(u64, State, u64)> {
        let running = |state| matches!(state, Waiting | Launching | Limited);
        log.lock()
            .unwrap()
            .iter()
            .copied()
            .filter(|(_, state, _)| !running(*state))
            .collect()
    }

    #[tokio::test(start_paused = true)]
    async fn launches_in_order_with_the_gap_between() {
        let (queue, log) = start(8, |_, _| Ok(None));
        queue.add(&[1, 2, 3], &Target::User(9));
        queue.add(&[2], &Target::User(9));
        sleep(Duration::from_secs(60)).await;
        assert_eq!(ended(&log), [(1, Done, 0), (2, Done, 8), (3, Done, 16)]);
    }

    #[tokio::test(start_paused = true)]
    async fn waits_out_a_rate_limit_then_launches() {
        let (queue, log) = start(1, |user_id, tries| match (user_id, tries) {
            (1, 1) => Err(Error::RateLimited(None)),
            (1, 2) => Err(Error::RateLimited(Some(Duration::from_secs(10)))),
            _ => Ok(None),
        });
        queue.add(&[1, 2], &Target::User(9));
        sleep(Duration::from_secs(60)).await;
        assert_eq!(ended(&log), [(1, Done, 13), (2, Done, 14)]);
    }

    #[tokio::test(start_paused = true)]
    async fn gives_up_on_an_endless_rate_limit_and_goes_on() {
        let (queue, log) = start(1, |user_id, _| match user_id {
            1 => Err(Error::RateLimited(None)),
            _ => Ok(None),
        });
        queue.add(&[1, 2], &Target::User(9));
        sleep(Duration::from_secs(200)).await;
        assert_eq!(ended(&log), [(1, Failed, 46), (2, Done, 47)]);
    }

    #[tokio::test(start_paused = true)]
    async fn stop_clears_the_queue_and_new_launches_still_work() {
        let (queue, log) = start(8, |_, _| Ok(None));
        queue.add(&[1, 2, 3], &Target::User(9));
        assert!(queue.has(3) && !queue.has(9));
        sleep(Duration::from_secs(2)).await;
        queue.stop();
        sleep(Duration::from_secs(1)).await;
        assert_eq!(
            ended(&log),
            [(1, Done, 0), (2, Stopped, 2), (3, Stopped, 2)]
        );
        assert!(!queue.has(3));
        queue.add(&[2], &Target::User(9));
        sleep(Duration::from_secs(20)).await;
        assert_eq!(ended(&log).last(), Some(&(2, Done, 8)));
    }
}
