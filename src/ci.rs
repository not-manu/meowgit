use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use gix::ObjectId;
use unicode_width::UnicodeWidthStr;

use crate::format::ago;
use crate::gh::{self, Fetch, Trouble};
use crate::text::{fit, prefix};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Success,
    Failure,
    Cancelled,
    Skipped,
    Pending,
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
            ("pending" | "waiting", _) => State::Pending,
            _ => State::Queued,
        }
    }

    fn rank(self) -> u8 {
        match self {
            State::Skipped => 0,
            State::Cancelled => 1,
            State::Success => 2,
            State::Pending => 3,
            State::Queued => 4,
            State::Failure => 5,
            State::Running => 6,
        }
    }

    pub fn active(self) -> bool {
        matches!(self, State::Pending | State::Queued | State::Running)
    }

    pub fn took(self, started: i64, completed: i64) -> String {
        match self {
            State::Pending if started > 0 => "pending".into(),
            State::Queued if started > 0 => "queued".into(),
            _ => duration(started, completed),
        }
    }

    pub fn no_jobs(self) -> &'static str {
        match self {
            State::Pending => "waiting for another run",
            State::Queued | State::Running => "no jobs yet",
            _ => "no jobs ran",
        }
    }

    pub fn from_u32(n: u32) -> State {
        [State::Success, State::Failure, State::Cancelled, State::Skipped, State::Pending, State::Queued, State::Running][n as usize % 7]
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

#[derive(Clone)]
pub struct Step {
    pub name: String,
    pub state: State,
    pub started: i64,
    pub completed: i64,
}

pub struct Job {
    pub id: u64,
    pub step: Step,
    pub steps: Vec<Step>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Place {
    pub job: u64,
    pub step: Option<usize>,
}

pub struct Row {
    pub depth: usize,
    pub step: Step,
    pub extra: String,
    pub place: Option<Place>,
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
const JOBS_JQ: &str = r#".jobs[] | (["J", .name, .status, .conclusion, (.startedAt|fromdateiso8601? // 0), (.completedAt|fromdateiso8601? // 0), .databaseId] | @tsv), (.steps[] | ["S", .name, .status, .conclusion, (.startedAt|fromdateiso8601? // 0), (.completedAt|fromdateiso8601? // 0)] | @tsv)"#;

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
        if self.trouble.as_ref().is_some_and(Trouble::blocks) {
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

    pub fn jobs(&mut self, run: u64, ids: bool) -> Option<&[Job]> {
        let complete = |jobs: &Vec<Job>| !ids || jobs.iter().all(|j| j.id > 0);
        let fresh = self.jobs.get(&run).is_some_and(complete) && !self.stale.contains(&run);
        if !fresh && !self.jobs_rx.contains_key(&run) && !self.jobs_failed.contains(&run) {
            self.stale.remove(&run);
            let cached = self.cache_path(run).and_then(|p| std::fs::read_to_string(p).ok()).map(|text| parse_jobs(&text));
            let fetch = !cached.as_ref().is_some_and(complete);
            if let Some(jobs) = cached {
                self.jobs.insert(run, jobs);
            }
            if fetch && let Some(slug) = self.slug.clone() {
                let args = vec!["run".into(), "view".into(), run.to_string(), "-R".into(), slug, "--json".into(), "jobs".into(), "--jq".into(), JOBS_JQ.into()];
                self.jobs_rx.insert(run, gh::fetch(args));
            }
        }
        self.jobs.get(&run).map(Vec::as_slice)
    }

    pub fn job(&self, run: u64, id: u64) -> Option<&Job> {
        self.jobs.get(&run)?.iter().find(|j| j.id == id)
    }

    pub fn jobs_failed(&self, run: u64) -> bool {
        self.jobs_failed.contains(&run)
    }

    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        match self.runs_rx.as_ref().map(Receiver::try_recv) {
            Some(Ok(result)) => {
                self.runs_rx = None;
                let result = result.and_then(|text| if text.trim().is_empty() || text.lines().any(|l| parse_run(l).is_some()) { Ok(text) } else { Err(Trouble::Failed(gh::UNREADABLE.into())) });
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
            let Some(text) = text.filter(|t| t.trim().is_empty() || !parse_jobs(t).is_empty()) else {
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

    pub fn open_job(&self, job: u64) {
        let Some(slug) = &self.slug else { return };
        gh::detach("gh", &["run", "view", "--job", &job.to_string(), "-R", slug, "--web"]);
    }

    pub fn rows(&mut self, runs: &[u64], all_steps: bool) -> Vec<Option<Row>> {
        let row = |depth, state, started, completed, name: &str, extra: String| Some(Row { depth, step: Step { name: name.into(), state, started, completed }, extra, place: None });
        let placed = |depth, step: &Step, place: Place| Some(Row { depth, step: step.clone(), extra: String::new(), place: (place.job > 0).then_some(place) });
        let mut rows: Vec<Option<Row>> = Vec::new();
        for &id in runs {
            let Some(run) = self.runs.iter().find(|r| r.id == id) else { continue };
            let mut extra = vec![run.event.clone(), ago(run.created)];
            if all_steps {
                let short = run.sha.to_hex_with_len(7).to_string();
                extra.splice(0..0, [run.branch.clone(), short]);
            }
            let state = run.state;
            let end = if state.active() { 0 } else { run.updated };
            rows.push(row(0, state, run.started, end, &run.workflow, extra.join("  ·  ")));
            let failed = self.jobs_failed.contains(&id);
            let Some(jobs) = self.jobs(id, all_steps) else {
                rows.push(row(1, if failed { State::Skipped } else { State::Queued }, 0, 0, if failed { "couldn't load jobs" } else { "loading jobs" }, String::new()));
                continue;
            };
            if jobs.is_empty() && all_steps {
                rows.push(row(1, if state.active() { state } else { State::Skipped }, 0, 0, state.no_jobs(), String::new()));
            }
            for job in jobs {
                if all_steps {
                    rows.push(None);
                }
                rows.push(placed(1, &job.step, Place { job: job.id, step: None }));
                for (i, s) in job.steps.iter().enumerate().filter(|(_, s)| all_steps || s.state == State::Failure) {
                    rows.push(placed(2, s, Place { job: job.id, step: Some(i) }));
                }
            }
        }
        for r in rows.iter_mut().flatten() {
            r.step.name.truncate(prefix(&r.step.name, if r.depth == 0 { 40 } else { 56 - r.depth * 4 }));
        }
        let col = rows.iter().flatten().map(|r| r.depth * 4 + r.step.name.width()).max().unwrap_or(0);
        for r in rows.iter_mut().flatten() {
            r.step.name = fit(&r.step.name, col - r.depth * 4);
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
            ("J", _) => jobs.push(Job { id: f.get(6).and_then(|id| id.parse().ok()).unwrap_or(0), step, steps: Vec::new() }),
            _ => {}
        }
    }
    jobs
}

pub fn glyph(state: State) -> &'static str {
    match state {
        State::Success => "✓",
        State::Failure => "✗",
        State::Running => "●",
        State::Queued => "○",
        State::Pending => "◌",
        State::Cancelled => "-",
        State::Skipped => "⊘",
    }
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
    fn unreadable_answers_are_trouble_and_never_cached() {
        let mut ci = ci("unreadable");
        assert!(!arrive(&mut ci, Ok("{\"broken\": [")));
        assert_eq!((ci.loaded, &ci.trouble), (false, &Some(Trouble::Failed(gh::UNREADABLE.into()))));
        assert!(!ci.dir.join("mg-ci").exists());
        std::fs::remove_dir_all(&ci.dir).unwrap();
    }

    #[test]
    fn job_files_without_ids_are_shown_but_not_opened() {
        let mut ci = ci("old-jobs");
        ci.set_runs(&format!("7\t{}\tcompleted\tfailure\tci\tpush\tmain\t1\t2\t3\ttitle\n", "a".repeat(40)));
        std::fs::create_dir_all(ci.dir.join("mg-ci-jobs")).unwrap();
        let file = ci.cache_path(7).unwrap();
        let places = |ci: &mut Ci| ci.rows(&[7], true).into_iter().flatten().map(|r| r.place).collect::<Vec<_>>();
        std::fs::write(&file, "J\tbuild\tcompleted\tfailure\t1\t2\nS\ttest\tcompleted\tfailure\t1\t2\n").unwrap();
        assert_eq!(places(&mut ci), [None, None, None]);
        assert!(ci.jobs(7, false).is_some_and(|jobs| jobs.len() == 1 && jobs[0].steps.len() == 1));
        std::fs::write(&file, "J\tbuild\tcompleted\tfailure\t1\t2\t70\nS\ttest\tcompleted\tfailure\t1\t2\n").unwrap();
        assert_eq!(places(&mut ci), [None, Some(Place { job: 70, step: None }), Some(Place { job: 70, step: Some(0) })]);
        std::fs::remove_dir_all(&ci.dir).unwrap();
    }

    #[test]
    fn runs_that_have_not_started_say_why_instead_of_counting() {
        let mut ci = ci("waiting");
        let run = |id: u64, status: &str, conclusion: &str| format!("{id}\t{}\t{status}\t{conclusion}\tDeploy\tpush\tmain\t5\t5\t6\ttitle\n", "a".repeat(40));
        ci.set_runs(&[run(4, "pending", ""), run(3, "completed", "skipped"), run(2, "queued", ""), run(1, "completed", "success")].concat());
        assert_eq!(ci.runs.iter().map(|r| r.state).collect::<Vec<_>>(), [State::Pending, State::Skipped, State::Queued, State::Success]);
        assert_eq!(ci.runs.iter().map(|r| r.state.took(r.started, r.updated)).collect::<Vec<_>>(), ["pending", "1s", "queued", "1s"]);
        assert_eq!(ci.state(&ci.runs[0].sha), Some(State::Queued));
        assert!(ci.watching());
        ci.stale.clear();
        ci.jobs.extend([(4, Vec::new()), (3, Vec::new()), (2, parse_jobs("J\tdeploy\tqueued\t\t5\t-62135596800\t70\n"))]);
        let mut first = |id| ci.rows(&[id], true).into_iter().flatten().nth(1).map(|r| (r.step.state, r.step.name.trim_end().to_string(), r.step.state.took(r.step.started, r.step.completed))).unwrap();
        assert_eq!(first(4), (State::Pending, "waiting for another run".into(), String::new()));
        assert_eq!(first(3), (State::Skipped, "no jobs ran".into(), String::new()));
        assert_eq!(first(2), (State::Queued, "deploy".into(), "queued".into()));
        std::fs::remove_dir_all(&ci.dir).unwrap();
    }

    #[test]
    fn states_survive_being_packed_into_a_diff_line() {
        for state in [State::Success, State::Failure, State::Cancelled, State::Skipped, State::Pending, State::Queued, State::Running] {
            assert_eq!(State::from_u32(state as u32), state);
        }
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
        ci.jobs.insert(7, parse_jobs("J\tbuild 🌈\tcompleted\tsuccess\t1\t2\t70\nS\t日本語\tcompleted\tsuccess\t1\t2\n"));
        assert!(ci.rows(&[7], true).iter().flatten().all(|r| r.depth * 4 + r.step.name.width() == 14));
        ci.jobs.clear();
        ci.jobs_failed.insert(7);
        assert_eq!(names(ci.rows(&[7], false))[1], some("couldn't load jobs"));
        std::fs::remove_dir_all(&ci.dir).unwrap();
    }
}
