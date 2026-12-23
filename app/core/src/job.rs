//! Long jobs as a list of tasks. The demo plays them back with made-up times.

use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
pub struct Task {
    pub title: &'static str,
    /// Demo length in milliseconds.
    pub ms: u32,
    /// Shown under the picture while this task runs, with the part to point at.
    pub steps: Vec<Step>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Step {
    pub title: String,
    pub detail: String,
    pub part: Option<&'static str>,
}

fn step(title: &str, detail: &str, part: Option<&'static str>) -> Step {
    Step { title: title.into(), detail: detail.into(), part }
}

fn task(title: &'static str, ms: u32, steps: Vec<Step>) -> Task {
    Task { title, ms, steps }
}

pub fn build(report: &crate::Report) -> Vec<Task> {
    use crate::report::PartKind::*;
    let part = |kind| report.parts.iter().find(|p| p.kind == kind).map(|p| p.model.clone()).unwrap_or_default();
    vec![
        task("Download OpenCore", 1100, vec![step("Downloading", "OpenCore", None)]),
        task("Download drivers for your parts", 1500, vec![step("Downloading", "Drivers for your parts", None)]),
        task("Download the macOS installer from Apple", 2600, vec![step("Downloading", "The macOS installer, from Apple", None)]),
        task("Write the settings", 3600, vec![
            step("Setting up the processor", &part(Cpu), Some("cpu")),
            step("Setting up graphics", &part(Gpu), Some("gpu")),
            step("Setting up sound", &part(Sound), Some("sound")),
            step("Setting up the network", &part(Cable), Some("cable")),
        ]),
        task("Check every file", 1400, vec![step("Checking", "Every file is read once more", None)]),
    ]
}

pub fn write() -> Vec<Task> {
    vec![
        task("Erase the stick", 1300, vec![]),
        task("Copy the macOS installer", 3400, vec![]),
        task("Copy your startup files and guide", 1800, vec![]),
        task("Read everything back to check", 2400, vec![]),
    ]
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Progress {
    pub task: usize,
    pub step: usize,
    /// From 0 to 1 over the whole job.
    pub part: f64,
    pub seconds_left: u32,
    pub done: bool,
}

/// Where the job stands after `elapsed` milliseconds.
pub fn progress(tasks: &[Task], elapsed: u32) -> Progress {
    let total: u32 = tasks.iter().map(|t| t.ms).sum();
    if elapsed >= total {
        return Progress { task: tasks.len(), step: 0, part: 1.0, seconds_left: 0, done: true };
    }
    let mut start = 0;
    for (i, t) in tasks.iter().enumerate() {
        if elapsed < start + t.ms {
            let inside = (elapsed - start) as usize;
            return Progress {
                task: i,
                step: inside * t.steps.len() / t.ms as usize,
                part: f64::from(elapsed) / f64::from(total),
                seconds_left: (total - elapsed).div_ceil(1000),
                done: false,
            };
        }
        start += t.ms;
    }
    unreachable!("elapsed is below the total")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_only_moves_forward() {
        for tasks in [build(&crate::sample::ready()), write()] {
            let total: u32 = tasks.iter().map(|t| t.ms).sum();
            let mut last = progress(&tasks, 0);
            assert_eq!((last.task, last.step, last.done), (0, 0, false));
            for ms in (0..total + 50).step_by(7) {
                let now = progress(&tasks, ms);
                assert!(now.part >= last.part && now.task >= last.task);
                assert!(now.done || now.step < tasks[now.task].steps.len().max(1));
                last = now;
            }
            assert!(last.done && last.part == 1.0);
        }
    }

    #[test]
    fn nothing_is_erased_before_the_download() {
        // A lost connection must not leave someone with an empty stick.
        assert!(build(&crate::sample::ready()).iter().any(|t| t.title.contains("from Apple")));
        assert!(write().iter().all(|t| !t.title.contains("Download")));
    }
}
