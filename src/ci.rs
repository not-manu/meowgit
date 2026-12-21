use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use gix::ObjectId;

use crate::format::ago;
use crate::gh::{self, Fetch, Trouble};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum State {
    Success,
    Failure,
    Cancelled,
    Skipped,
    Queued,
    Running,
}

impl State {
    fn parse(status: &str, conclusion: &str) -> State {
        match (status, conclusion) {
            ("in_progress", _) => State::Running,
            ("completed", "success") => State::Success,
            ("completed", "cancelled") => State::Cancelled,
            ("completed", "skipped" | "neutral" | "stale") => State::Skipped,
            ("completed", _) => State::Failure,
            _ => State::Queued,
        }
    }

    fn rank(self) -> u8 {
        match self {
            State::Skipped => 0,
            State::Cancelled => 1,
            State::Success => 2,
            State::Queued => 3,
            State::Failure => 4,
            State::Running => 5,
        }
    }

    pub fn active(self) -> bool {
        matches!(self, State::Queued | State::Running)
    }

    pub fn from_u32(n: u32) -> State {
        [State::Success, State::Failure, State::Cancelled, State::Skipped, State::Queued, State::Running][n as usize % 6]
    }
}

pub struct Run {
    pub id: u64,
    pub sha: ObjectId,
    pub state: State,
    pub workflow: String,
    pub event: String,
    pub branch: String,
    pub created: i64,
    pub started: i64,
    pub updated: i64,
    pub title: String,
}

pub struct Step {
    pub name: String,
    pub state: State,
    pub started: i64,
    pub completed: i64,
}

pub struct Job {
    pub step: Step,
    pub steps: Vec<Step>,
}

pub struct Row {
    pub depth: usize,
    pub step: Step,
    pub extra: String,
}

pub struct Ci {
    slug: Option<String>,
    dir: PathBuf,
    pub runs: Vec<Run>,
    pub loaded: bool,
    pub trouble: Option<Trouble>,
    by_sha: HashMap<ObjectId, State>,
    runs_rx: Option<Fetch>,
    fetched: Option<Instant>,
    watch: Option<Instant>,
    jobs: HashMap<u64, Vec<Job>>,
    jobs_rx: HashMap<u64, Fetch>,
    jobs_failed: HashSet<u64>,
    stale: HashSet<u64>,
}

const RUNS_JQ: &str = r#".[] | [.databaseId, .headSha, .status, .conclusion, .workflowName, .event, .headBranch, (.createdAt|fromdateiso8601? // 0), (.startedAt|fromdateiso8601? // 0), (.updatedAt|fromdateiso8601? // 0), .displayTitle] | @tsv"#;
const JOBS_JQ: &str = r#".jobs[] | (["J", .name, .status, .conclusion, (.startedAt|fromdateiso8601? // 0), (.completedAt|fromdateiso8601? // 0)] | @tsv), (.steps[] | ["S", .name, .status, .conclusion, (.startedAt|fromdateiso8601? // 0), (.completedAt|fromdateiso8601? // 0)] | @tsv)"#;

impl Ci {
    pub fn new(slug: Option<String>, dir: PathBuf) -> Self {
        let mut ci = Ci {
            slug,
            dir,
            runs: Vec::new(),
            loaded: false,
            trouble: None,
            by_sha: HashMap::new(),
            runs_rx: None,
            fetched: None,
            watch: None,
            jobs: HashMap::new(),
            jobs_rx: HashMap::new(),
            jobs_failed: HashSet::new(),
            stale: HashSet::new(),
        };
        if ci.slug.is_some()
            && let Ok(text) = std::fs::read_to_string(ci.dir.join("mg-ci"))
        {
            ci.set_runs(&text);
        }
        ci
    }

    pub fn state(&self, id: &ObjectId) -> Option<State> {
        self.by_sha.get(id).copied()
    }

    pub fn for_commit(&self, id: &ObjectId) -> impl Iterator<Item = &Run> {
        self.runs.iter().filter(move |r| r.sha == *id)
    }

    pub fn fetching(&self) -> bool {
        self.runs_rx.is_some() || !self.jobs_rx.is_empty()
    }

    pub fn busy(&self) -> bool {
        self.runs_rx.is_some() || !self.jobs_rx.is_empty() || self.watching()
    }

    fn watching(&self) -> bool {
        if matches!(self.trouble, Some(Trouble::Missing | Trouble::LoggedOut)) {
            return false;
        }
        self.runs.iter().any(|r| r.state.active()) || self.watch.is_some_and(|t| t.elapsed() < Duration::from_secs(120))
    }

    pub fn watch(&mut self) {
        self.watch = Some(Instant::now());
        self.refresh(true);
    }

    pub fn retry(&mut self) {
        self.trouble = None;
        self.runs_rx = None;
        self.fetched = None;
        self.refresh(true);
    }

    pub fn refresh(&mut self, force: bool) {
        let Some(slug) = self.slug.clone() else { return };
        let fresh = self.fetched.is_some_and(|t| t.elapsed() < Duration::from_secs(if force { 2 } else { 15 }));
        if self.runs_rx.is_some() || fresh {
            return;
        }
        self.fetched = Some(Instant::now());
        self.jobs_failed.clear();
        let fields = "databaseId,headSha,status,conclusion,workflowName,event,headBranch,createdAt,startedAt,updatedAt,displayTitle";
        self.runs_rx = Some(gh::fetch(vec!["run".into(), "list".into(), "-R".into(), slug, "-L".into(), "100".into(), "--json".into(), fields.into(), "--jq".into(), RUNS_JQ.into()]));
    }

    pub fn jobs(&mut self, run: u64) -> Option<&[Job]> {
        let fresh = self.jobs.contains_key(&run) && !self.stale.contains(&run);
        if !fresh && !self.jobs_rx.contains_key(&run) && !self.jobs_failed.contains(&run) {
            self.stale.remove(&run);
            match self.cache_path(run).and_then(|p| std::fs::read_to_string(p).ok()) {
                Some(text) => {
                    self.jobs.insert(run, parse_jobs(&text));
                }
                None => {
                    if let Some(slug) = self.slug.clone() {
                        let args = vec!["run".into(), "view".into(), run.to_string(), "-R".into(), slug, "--json".into(), "jobs".into(), "--jq".into(), JOBS_JQ.into()];
                        self.jobs_rx.insert(run, gh::fetch(args));
                    }
                }
            }
        }
        self.jobs.get(&run).map(Vec::as_slice)
    }

    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        match self.runs_rx.as_ref().map(Receiver::try_recv) {
            Some(Ok(result)) => {
                self.runs_rx = None;
                self.trouble = result.as_ref().err().cloned();
                if let Ok(text) = result {
                    let _ = std::fs::write(self.dir.join("mg-ci"), &text);
                    changed = self.set_runs(&text);
                }
            }
            Some(Err(TryRecvError::Disconnected)) => self.runs_rx = None,
            _ => {}
        }
        let mut done = Vec::new();
        for (&run, rx) in &self.jobs_rx {
            match rx.try_recv() {
                Ok(text) => done.push((run, text.ok())),
                Err(TryRecvError::Disconnected) => done.push((run, None)),
                Err(TryRecvError::Empty) => {}
            }
        }
        for (run, text) in done {
            self.jobs_rx.remove(&run);
            changed = true;
            let Some(text) = text else {
                self.jobs_failed.insert(run);
                continue;
            };
            if let Some(path) = self.cache_path(run) {
                let _ = std::fs::create_dir_all(self.dir.join("mg-ci-jobs"));
                let _ = std::fs::write(path, &text);
            }
            self.jobs.insert(run, parse_jobs(&text));
        }
        if self.watching() && self.fetched.is_none_or(|t| t.elapsed() > Duration::from_secs(8)) {
            self.refresh(true);
        }
        changed
    }

    pub fn open(&self, run: u64) {
        let Some(slug) = &self.slug else { return };
        gh::detach("gh", &["run", "view", &run.to_string(), "-R", slug, "--web"]);
    }

    pub fn rows(&mut self, runs: &[u64], all_steps: bool) -> Vec<Option<Row>> {
        let row = |depth, state, started, completed, name: &str, extra: String| Some(Row { depth, step: Step { name: name.into(), state, started, completed }, extra });
        let mut rows: Vec<Option<Row>> = Vec::new();
        for &id in runs {
            let Some(run) = self.runs.iter().find(|r| r.id == id) else { continue };
            let mut extra = vec![run.event.clone(), ago(run.created)];
            if all_steps {
                let short = run.sha.to_hex_with_len(7).to_string();
                extra.splice(0..0, [run.branch.clone(), short]);
            }
            let end = if run.state.active() { 0 } else { run.updated };
            rows.push(row(0, run.state, run.started, end, &run.workflow, extra.join("  ·  ")));
            let failed = self.jobs_failed.contains(&id);
            let Some(jobs) = self.jobs(id) else {
                rows.push(row(1, if failed { State::Skipped } else { State::Queued }, 0, 0, if failed { "couldn't load jobs" } else { "loading jobs" }, String::new()));
                continue;
            };
            for job in jobs {
                if all_steps {
                    rows.push(None);
                }
                let s = &job.step;
                rows.push(row(1, s.state, s.started, s.completed, &s.name, String::new()));
                for s in job.steps.iter().filter(|s| all_steps || s.state == State::Failure) {
                    rows.push(row(2, s.state, s.started, s.completed, &s.name, String::new()));
                }
            }
        }
        let name = |r: &Row| -> String { r.step.name.chars().take(if r.depth == 0 { 40 } else { 56 - r.depth * 4 }).collect() };
        let col = rows.iter().flatten().map(|r| r.depth * 4 + name(r).chars().count()).max().unwrap_or(0);
        for r in rows.iter_mut().flatten() {
            r.step.name = format!("{:<w$}", name(r), w = col - r.depth * 4);
        }
        rows
    }

    fn cache_path(&self, run: u64) -> Option<PathBuf> {
        let run = self.runs.iter().find(|r| r.id == run).filter(|r| !r.state.active())?;
        Some(self.dir.join("mg-ci-jobs").join(format!("{}-{}", run.id, run.updated)))
    }

    fn set_runs(&mut self, text: &str) -> bool {
        self.loaded = true;
        let runs: Vec<Run> = text.lines().filter_map(parse_run).collect();
        let stale: Vec<u64> = runs
            .iter()
            .filter(|r| r.state.active() || !self.runs.iter().any(|o| o.id == r.id && o.updated == r.updated))
            .map(|r| r.id)
            .collect();
        let changed = !stale.is_empty() || runs.len() != self.runs.len();
        self.stale.extend(stale);
        self.by_sha.clear();
        for r in &runs {
            let state = self.by_sha.entry(r.sha).or_insert(r.state);
            if r.state.rank() > state.rank() {
                *state = r.state;
            }
        }
        self.runs = runs;
        changed
    }
}

fn unescape(s: &str) -> String {
    s.split("\\n").next().unwrap_or_default().replace("\\t", " ").replace("\\\\", "\\")
}

fn parse_run(line: &str) -> Option<Run> {
    let f: Vec<&str> = line.split('\t').collect();
    if f.len() < 11 {
        return None;
    }
    Some(Run {
        id: f[0].parse().ok()?,
        sha: ObjectId::from_hex(f[1].as_bytes()).ok()?,
        state: State::parse(f[2], f[3]),
        workflow: unescape(f[4]),
        event: f[5].to_string(),
        branch: unescape(f[6]),
        created: f[7].parse().unwrap_or(0),
        started: f[8].parse().unwrap_or(0),
        updated: f[9].parse().unwrap_or(0),
        title: unescape(f[10]),
    })
}

fn parse_jobs(text: &str) -> Vec<Job> {
    let mut jobs: Vec<Job> = Vec::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() < 6 {
            continue;
        }
        let step = Step {
            name: unescape(f[1]),
            state: State::parse(f[2], f[3]),
            started: f[4].parse().unwrap_or(0),
            completed: f[5].parse().unwrap_or(0),
        };
        match (f[0], jobs.last_mut()) {
            ("S", Some(job)) => job.steps.push(step),
            _ => jobs.push(Job { step, steps: Vec::new() }),
        }
    }
    jobs
}

pub fn duration(started: i64, completed: i64) -> String {
    if started <= 0 {
        return String::new();
    }
    let end = if completed > 0 { completed } else { now() };
    let s = (end - started).max(0);
    match s {
        0..60 => format!("{s}s"),
        60..3600 => format!("{}m{:02}s", s / 60, s % 60),
        _ => format!("{}h{:02}m", s / 3600, s % 3600 / 60),
    }
}

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ci(name: &str) -> Ci {
        let dir = std::env::temp_dir().join(format!("mg-ci-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Ci::new(None, dir)
    }

    fn arrive(ci: &mut Ci, result: Result<&str, Trouble>) -> bool {
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(result.map(String::from)).unwrap();
        ci.runs_rx = Some(rx);
        ci.poll()
    }

    #[test]
    fn trouble_keeps_known_runs_until_a_fetch_works() {
        let mut ci = ci("trouble");
        let run = format!("7\t{}\tcompleted\tsuccess\tci\tpush\tmain\t1\t2\t3\ttitle\n", "a".repeat(40));
        assert!(!ci.loaded);
        assert!(!arrive(&mut ci, Err(Trouble::Failed("offline".into()))));
        assert!(!ci.loaded && ci.trouble == Some(Trouble::Failed("offline".into())));
        assert!(arrive(&mut ci, Ok(&run)));
        assert!(ci.loaded && ci.trouble.is_none());
        arrive(&mut ci, Err(Trouble::LoggedOut));
        assert_eq!((ci.runs.len(), &ci.trouble), (1, &Some(Trouble::LoggedOut)));
        assert!(arrive(&mut ci, Ok("")));
        assert!(ci.runs.is_empty() && ci.trouble.is_none());
        std::fs::remove_dir_all(&ci.dir).unwrap();
    }

    #[test]
    fn rows_line_up_and_say_when_jobs_fail() {
        let mut ci = ci("rows");
        ci.set_runs(&format!("7\t{}\tcompleted\tfailure\tci\tpush\tmain\t1\t2\t3\ttitle\n", "a".repeat(40)));
        ci.stale.clear();
        ci.jobs.insert(7, parse_jobs("J\tbuild\tcompleted\tsuccess\t1\t2\nS\tcheckout\tcompleted\tsuccess\t1\t2\nS\tcargo test\tcompleted\tfailure\t1\t2\n"));
        let names = |rows: Vec<Option<Row>>| rows.into_iter().map(|r| r.map(|r| r.step.name)).collect::<Vec<_>>();
        let some = |s: &str| Some(s.to_string());
        assert_eq!(names(ci.rows(&[7], true)), [some("ci                "), None, some("build         "), some("checkout  "), some("cargo test")]);
        assert_eq!(names(ci.rows(&[7], false)), [some("ci                "), some("build         "), some("cargo test")]);
        ci.jobs.clear();
        ci.jobs_failed.insert(7);
        assert_eq!(names(ci.rows(&[7], false))[1], some("couldn't load jobs"));
        std::fs::remove_dir_all(&ci.dir).unwrap();
    }
}
