//! The bar of a long job. It only moves forward, and it says how long something takes only once
//! that was measured.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

pub(crate) struct Bar {
    /// How much of the whole bar each task takes. Together 1.
    share: Vec<f64>,
    last: Mutex<Last>,
}

struct Last {
    task: usize,
    part: f64,
    /// What is measured, since when, and where it began.
    pace: Option<(&'static str, Instant, u64)>,
}

/// Before that, a guess would jump around.
const MEASURE: Duration = Duration::from_secs(5);

impl Bar {
    pub fn new(share: &[f64]) -> Bar {
        Bar { share: share.to_vec(), last: Mutex::new(Last { task: 0, part: 0.0, pace: None }) }
    }

    /// `inside` is the place in this task, from 0 to 1. Gives the task and the part of the whole.
    pub fn at(&self, task: usize, inside: f64) -> (usize, f64) {
        let before: f64 = self.share.iter().take(task).sum();
        let own = self.share.get(task).copied().unwrap_or_default();
        let part = (before + own * inside.clamp(0.0, 1.0)).min(1.0);
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        (last.task, last.part) = (last.task.max(task), last.part.max(part));
        (last.task, last.part)
    }

    /// How long the rest of `what` takes at the speed so far. Empty as long as nobody can know it.
    pub fn left(&self, what: &'static str, done: u64, total: u64) -> String {
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        let now = Instant::now();
        let (_, mut since, from) = *last.pace.take_if(|pace| pace.0 == what).get_or_insert((what, now, done));
        // As long as nothing has come, nothing is measured.
        if done <= from {
            since = now;
        }
        last.pace = Some((what, since, from));
        time_left(now.duration_since(since), done.saturating_sub(from), total.saturating_sub(done))
    }

    /// Nothing moves for a while, for example without internet. That time says nothing about the speed.
    pub fn pause(&self) {
        self.last.lock().unwrap_or_else(PoisonError::into_inner).pace = None;
    }
}

fn time_left(passed: Duration, done: u64, rest: u64) -> String {
    if passed < MEASURE || done == 0 || rest == 0 {
        return String::new();
    }
    let seconds = passed.as_secs_f64() * rest as f64 / done as f64;
    match (seconds / 60.0).ceil() as u64 {
        0 | 1 => "Less than a minute left".into(),
        // It hardly moves, so a number would only frighten.
        minutes if minutes > 48 * 60 => String::new(),
        minutes if minutes > 120 => format!("About {} hours left", minutes.div_ceil(60)),
        minutes => format!("About {minutes} minutes left"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_never_goes_back() {
        let bar = Bar::new(&[0.1, 0.9]);
        assert_eq!(bar.at(0, 1.0), (0, 0.1));
        assert_eq!(bar.at(1, 0.5), (1, 0.55));
        assert_eq!(bar.at(1, 0.2), (1, 0.55));
        assert_eq!(bar.at(0, 0.0), (1, 0.55));
        assert_eq!(bar.at(1, 7.0), (1, 1.0));
    }

    #[test]
    fn the_time_is_told_only_after_it_was_measured() {
        let s = Duration::from_secs;
        assert_eq!(time_left(s(4), 100, 900), "");
        assert_eq!(time_left(s(10), 0, 900), "");
        assert_eq!(time_left(s(10), 100, 900), "About 2 minutes left");
        assert_eq!(time_left(s(10), 500, 500), "Less than a minute left");
        assert_eq!(time_left(s(60), 1, 1_000_000), "");
        assert_eq!(time_left(s(60), 1, 120), "About 120 minutes left");
        assert_eq!(time_left(s(60), 1, 290), "About 5 hours left");
        assert_eq!(Bar::new(&[1.0]).left("a", 5, 10), "");
    }

    /// Half of it came in ten seconds, and then there was no internet for two minutes. Not longer:
    /// in Windows this clock begins when the PC starts, and a test PC may have been on for minutes only.
    #[test]
    fn a_pause_is_not_part_of_the_speed() {
        let began = |ago: u64| Instant::now().checked_sub(Duration::from_secs(ago)).unwrap();
        let bar = Bar::new(&[1.0]);
        let since = |ago| bar.last.lock().unwrap().pace = Some(("a", began(ago), 0));
        since(10);
        assert_eq!(bar.left("a", 500, 1000), "Less than a minute left");
        since(130);
        assert_eq!(bar.left("a", 500, 1000), "About 3 minutes left");
        bar.pause();
        assert_eq!(bar.left("a", 500, 1000), "");
        // It is measured from the first new byte on.
        bar.last.lock().unwrap().pace = Some(("a", began(60), 500));
        assert_eq!(bar.left("a", 500, 1000), "");
        assert!(bar.last.lock().unwrap().pace.unwrap().1.elapsed() < Duration::from_secs(5));
    }
}
