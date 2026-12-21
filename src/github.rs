use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};

use crate::ci::{Ci, Place, Row, Run, State, Step};
use crate::edit::Edit;
use crate::gh::{self, Fetch, Trouble};
use crate::logs::{self, Log, News};
use crate::threads::{Kind, Threads};

pub const SIGNATURE: &str = "<sub>sent with [meowgit](https://github.com/not-manu/meowgit)</sub>";

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tab {
    Actions,
    Prs,
    Issues,
}

impl Tab {
    pub const ALL: [Tab; 3] = [Tab::Actions, Tab::Prs, Tab::Issues];

    pub fn name(self) -> &'static str {
        match self {
            Tab::Actions => "actions",
            Tab::Prs => "prs",
            Tab::Issues => "issues",
        }
    }

    pub fn next(self, forward: bool) -> Tab {
        let i = Tab::ALL.iter().position(|t| *t == self).unwrap_or(0);
        Tab::ALL[(i + if forward { 1 } else { Tab::ALL.len() - 1 }) % Tab::ALL.len()]
    }
}

pub struct RunView {
    pub id: u64,
    pub title: String,
    pub rows: Vec<Option<Row>>,
    at: Option<Place>,
}

impl RunView {
    fn places(&self) -> impl Iterator<Item = (usize, Place)> {
        self.rows.iter().enumerate().filter_map(|(i, r)| Some((i, r.as_ref()?.place?)))
    }

    pub fn moved(&self) -> bool {
        self.at.is_some()
    }

    pub fn cursor(&self) -> Option<usize> {
        let failed = |i: usize| self.rows[i].as_ref().is_some_and(|r| r.step.state == State::Failure);
        let chosen = self.places().find(|(_, place)| Some(*place) == self.at);
        let failed = || self.places().find(|(i, p)| p.step.is_some() && failed(*i)).or_else(|| self.places().find(|(i, _)| failed(*i)));
        chosen.or_else(failed).or_else(|| self.places().next()).map(|(i, _)| i)
    }

    pub fn place(&self) -> Option<Place> {
        self.rows[self.cursor()?].as_ref()?.place
    }

    pub fn step_by(&mut self, delta: isize) {
        let places: Vec<(usize, Place)> = self.places().collect();
        let Some(now) = self.cursor().and_then(|row| places.iter().position(|(i, _)| *i == row)) else { return };
        self.at = Some(places[now.saturating_add_signed(delta).min(places.len() - 1)].1);
    }

    pub fn choose(&mut self, row: usize) -> bool {
        let place = self.rows.get(row).and_then(|r| r.as_ref()?.place);
        let again = place.is_some() && place == self.place();
        self.at = place.or(self.at);
        again
    }
}

pub struct Find {
    pub input: Edit,
    pub typing: bool,
    pub hits: Vec<usize>,
}

pub enum Text {
    Reading(usize),
    Ready(Log),
    Failed(Trouble),
}

pub struct LogView {
    pub job: u64,
    pub name: String,
    pub steps: Vec<Step>,
    pub text: Text,
    pub find: Option<Find>,
    pub mark: Option<usize>,
    pub back: usize,
    want: Option<usize>,
    rx: Option<Receiver<News>>,
}

impl LogView {
    pub fn log(&self) -> Option<&Log> {
        if let Text::Ready(log) = &self.text { Some(log) } else { None }
    }

    pub fn len(&self) -> usize {
        self.log().map_or(0, |log| log.lines.len())
    }

    fn poll(&mut self) -> bool {
        let Some(rx) = &self.rx else { return false };
        loop {
            match rx.try_recv() {
                Ok(News::Reading(lines)) => self.text = Text::Reading(lines),
                Ok(News::Done(result)) => {
                    self.text = result.map_or_else(Text::Failed, Text::Ready);
                    self.rx = None;
                    return true;
                }
                Err(TryRecvError::Empty) => return false,
                Err(TryRecvError::Disconnected) => {
                    self.text = Text::Failed(Trouble::Failed("reading it crashed".into()));
                    self.rx = None;
                    return true;
                }
            }
        }
    }

    pub fn land(&mut self) -> usize {
        let Text::Ready(log) = &self.text else { return 0 };
        let failed = |s: &usize| self.steps.get(*s).is_some_and(|s| s.state == State::Failure);
        let step = self.want.or_else(|| (0..self.steps.len()).find(failed));
        self.mark = step.filter(failed).and_then(|s| log.first_error(s));
        self.mark.or(step.map(|s| log.start(s))).unwrap_or(0)
    }

    pub fn jump(&mut self, from: usize, forward: bool, errors: bool) -> Option<usize> {
        let stops: Vec<usize> = match (&self.text, &self.find) {
            (Text::Ready(log), _) if errors => log.errors().collect(),
            (_, Some(find)) => find.hits.clone(),
            _ => return None,
        };
        let from = self.mark.map_or(from, |mark| mark + forward as usize);
        let found = if forward { stops.iter().find(|&&i| i >= from).or(stops.first()) } else { stops.iter().rfind(|&&i| i < from).or(stops.last()) };
        self.mark = found.copied().or(self.mark);
        found.copied()
    }

    pub fn search(&mut self) {
        let Text::Ready(log) = &self.text else { return };
        if let Some(find) = &mut self.find {
            find.typing = false;
            find.hits = log.matches(&find.input.text);
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Reply {
    pub kind: Kind,
    pub number: u64,
    pub title: String,
}

impl Reply {
    pub fn key(&self) -> (Kind, u64) {
        (self.kind, self.number)
    }
}

struct Sending {
    reply: Reply,
    text: String,
    body: String,
    rx: Fetch,
}

#[derive(Default)]
pub struct Polled {
    pub ci: bool,
    pub view: bool,
    pub log: bool,
    pub sent: bool,
}

pub struct Github {
    pub slug: Option<String>,
    pub ci: Ci,
    pub tab: Tab,
    pub run_sel: usize,
    pub run: Option<RunView>,
    pub log: Option<LogView>,
    pub prs: Threads,
    pub issues: Threads,
    pub login: bool,
    pub unsent: Option<(Reply, String)>,
    pub drafts: HashMap<(Kind, u64), String>,
    sending: Option<Sending>,
    dir: PathBuf,
}

impl Github {
    pub fn new(slug: Option<String>, dir: PathBuf) -> Self {
        Github {
            ci: Ci::new(slug.clone(), dir.clone()),
            prs: Threads::new(Kind::Pr, slug.clone(), dir.clone()),
            issues: Threads::new(Kind::Issue, slug.clone(), dir.clone()),
            slug,
            dir,
            tab: Tab::Actions,
            run_sel: 0,
            run: None,
            log: None,
            login: false,
            unsent: None,
            drafts: HashMap::new(),
            sending: None,
        }
    }

    pub fn threads(&self) -> Option<&Threads> {
        match self.tab {
            Tab::Actions => None,
            Tab::Prs => Some(&self.prs),
            Tab::Issues => Some(&self.issues),
        }
    }

    pub fn threads_mut(&mut self) -> Option<&mut Threads> {
        match self.tab {
            Tab::Actions => None,
            Tab::Prs => Some(&mut self.prs),
            Tab::Issues => Some(&mut self.issues),
        }
    }

    pub fn open_tab(&mut self, tab: Tab) {
        self.tab = tab;
        self.log = None;
        if let Some(threads) = self.threads_mut() {
            threads.open();
        }
    }

    pub fn trouble(&self) -> Option<&Trouble> {
        self.threads().map_or(self.ci.trouble.as_ref(), |t| t.trouble.as_ref())
    }

    pub fn blocked(&self) -> Option<&Trouble> {
        self.trouble().filter(|t| t.blocks())
    }

    pub fn len(&self) -> usize {
        match self.threads() {
            _ if self.blocked().is_some() => 0,
            Some(threads) => threads.items.len(),
            None => self.ci.runs.len(),
        }
    }

    pub fn sel(&self) -> usize {
        self.threads().map_or(self.run_sel, |t| t.sel)
    }

    pub fn select(&mut self, i: usize) -> bool {
        let i = i.min(self.len().saturating_sub(1));
        let sel = match self.tab {
            Tab::Actions => &mut self.run_sel,
            Tab::Prs => &mut self.prs.sel,
            Tab::Issues => &mut self.issues.sel,
        };
        let changed = std::mem::replace(sel, i) != i;
        if changed {
            self.log = None;
        }
        changed
    }

    pub fn selected_run(&self) -> Option<&Run> {
        self.ci.runs.get(self.run_sel)
    }

    pub fn load_view(&mut self) {
        if let Some(threads) = self.threads_mut() {
            return threads.load_view();
        }
        let run = self.selected_run().map(|r| (r.id, r.title.clone()));
        self.run = run.map(|(id, title)| {
            let at = self.run.as_ref().filter(|r| r.id == id).and_then(|r| r.at);
            RunView { id, title, rows: self.ci.rows(&[id], true), at }
        });
    }

    pub fn view_len(&self) -> usize {
        match (self.threads(), &self.log) {
            (Some(threads), _) => threads.rows().len(),
            (None, Some(log)) => log.len(),
            (None, None) => self.run.as_ref().map_or(0, |r| r.rows.len() + 2),
        }
    }

    pub fn open_log(&mut self, back: usize) -> Result<(), &'static str> {
        let (Some(slug), Some(run)) = (self.slug.clone(), &self.run) else { return Err("no run selected") };
        let Some(place) = run.place() else {
            let none = self.ci.jobs(run.id, true).is_some_and(|jobs| jobs.is_empty());
            return Err(match self.ci.jobs_failed(run.id) {
                true => "couldn't load the jobs of this run",
                false if none => "no jobs ran",
                false => "still loading the jobs",
            });
        };
        let Some(job) = self.ci.job(run.id, place.job) else { return Err("still loading the jobs") };
        let step = place.step.and_then(|s| job.steps.get(s));
        match (job.step.state, step.map(|s| s.state)) {
            (state, _) if state.active() => return Err("the log is ready once the job is done"),
            (State::Skipped, _) => return Err("skipped, there is no log"),
            (_, Some(State::Skipped)) => return Err("this step was skipped, it has no log"),
            _ => {}
        }
        self.log = Some(LogView {
            job: job.id,
            name: job.step.name.clone(),
            steps: job.steps.clone(),
            text: Text::Reading(0),
            find: None,
            mark: None,
            back,
            want: place.step,
            rx: Some(logs::open(slug, self.dir.clone(), job.id, job.steps.clone())),
        });
        Ok(())
    }

    pub fn refresh(&mut self, force: bool) {
        self.ci.refresh(force);
        if let Some(threads) = self.threads_mut() {
            threads.refresh(force);
        }
    }

    pub fn retry(&mut self) {
        self.ci.retry();
        for threads in [&mut self.prs, &mut self.issues] {
            threads.retry();
        }
    }

    pub fn send(&mut self, reply: Reply, text: String, signed: bool) {
        let Some(slug) = self.slug.clone() else { return };
        let args = [reply.kind.command(), "comment", &reply.number.to_string(), "-R", &slug, "--body-file", "-"].map(String::from);
        let body = if signed { format!("{}\n\n{SIGNATURE}\n", text.trim_end()) } else { text.clone() };
        self.sending = Some(Sending { rx: gh::send(args.to_vec(), body.clone()), reply, text, body });
    }

    pub fn sending(&self) -> Option<&Reply> {
        self.sending.as_ref().map(|s| &s.reply)
    }

    fn poll_reply(&mut self) -> bool {
        let result = match self.sending.as_ref().map(|s| s.rx.try_recv()) {
            None | Some(Err(TryRecvError::Empty)) => return false,
            Some(Err(TryRecvError::Disconnected)) => Err(Trouble::Failed("gh crashed".into())),
            Some(Ok(result)) => result,
        };
        let Some(Sending { reply, text, body, .. }) = self.sending.take() else { return false };
        match result {
            Ok(_) => {
                let threads = if reply.kind == Kind::Pr { &mut self.prs } else { &mut self.issues };
                threads.add_comment(reply.number, &body);
                self.threads().is_some_and(|t| t.kind == reply.kind && t.selected().is_some_and(|t| t.number == reply.number))
            }
            Err(trouble) => {
                self.unsent = Some((reply.clone(), format!("not sent, {}", trouble.why())));
                self.drafts.insert(reply.key(), text);
                false
            }
        }
    }

    pub fn poll(&mut self, reading: bool) -> Polled {
        let sent = self.poll_reply();
        let run = self.selected_run().filter(|_| reading || self.run_sel > 0).map(|r| r.id);
        let ci = self.ci.poll();
        self.follow(run);
        let (prs, issues) = (self.prs.poll(), self.issues.poll());
        let view = match self.tab {
            Tab::Actions => ci,
            Tab::Prs => prs || sent,
            Tab::Issues => issues || sent,
        };
        Polled { ci, view, sent, log: self.log.as_mut().is_some_and(LogView::poll) }
    }

    fn follow(&mut self, run: Option<u64>) {
        let place = run.and_then(|id| self.ci.runs.iter().position(|r| r.id == id));
        self.run_sel = place.unwrap_or(self.run_sel).min(self.ci.runs.len().saturating_sub(1));
    }

    pub fn fetching(&self) -> bool {
        self.threads().map_or(self.ci.fetching(), Threads::fetching)
    }

    pub fn busy(&self) -> bool {
        let reading = self.log.as_ref().is_some_and(|l| l.rx.is_some());
        self.ci.busy() || self.prs.busy() || self.issues.busy() || self.sending.is_some() || self.unsent.is_some() || reading
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(id: u64) -> Run {
        Run { id, sha: gix::ObjectId::null(gix::hash::Kind::Sha1), state: State::Success, workflow: String::new(), event: String::new(), branch: String::new(), created: 0, started: 0, updated: 0, title: format!("run {id}") }
    }

    fn row(name: &str, state: State, place: Option<(u64, Option<usize>)>) -> Option<Row> {
        let step = Step { name: name.into(), state, started: 0, completed: 0 };
        Some(Row { depth: 1, step, extra: String::new(), place: place.map(|(job, step)| Place { job, step }) })
    }

    fn reply() -> Reply {
        Reply { kind: Kind::Pr, number: 12, title: "fix".into() }
    }

    #[test]
    fn only_an_unusable_cli_hides_the_runs() {
        let mut github = Github::new(None, PathBuf::new());
        github.ci.runs.extend([run(1), run(2)]);
        assert!(github.select(5) && github.sel() == 1);
        github.ci.trouble = Some(Trouble::Failed("offline".into()));
        assert_eq!((github.len(), github.blocked()), (2, None));
        github.ci.trouble = Some(Trouble::Missing);
        assert_eq!((github.len(), github.blocked()), (0, Some(&Trouble::Missing)));
    }

    #[test]
    fn new_runs_do_not_move_what_is_being_read() {
        let mut github = Github::new(None, PathBuf::new());
        github.ci.runs.extend([run(3), run(2), run(1)]);
        github.follow(Some(2));
        assert_eq!(github.run_sel, 1);
        github.ci.runs.insert(0, run(4));
        github.follow(Some(2));
        assert_eq!(github.run_sel, 2);
        github.ci.runs.truncate(1);
        github.follow(Some(2));
        assert_eq!(github.run_sel, 0);
    }

    #[test]
    fn tabs_wrap_around() {
        let mut tab = Tab::ALL[0];
        for _ in Tab::ALL {
            assert_eq!(tab.next(true).next(false), tab);
            tab = tab.next(true);
        }
        assert_eq!(tab, Tab::ALL[0]);
    }

    #[test]
    fn cursor_starts_at_the_failure_and_stays_on_its_step() {
        let rows = vec![
            row("ci", State::Failure, None),
            None,
            row("lint", State::Success, Some((1, None))),
            row("fmt", State::Success, Some((1, Some(0)))),
            None,
            row("test", State::Failure, Some((2, None))),
            row("cargo test", State::Failure, Some((2, Some(0)))),
        ];
        let mut view = RunView { id: 1, title: String::new(), rows, at: None };
        assert_eq!((view.cursor(), view.moved()), (Some(6), false));
        view.step_by(-1);
        view.step_by(-1);
        assert_eq!((view.cursor(), view.moved()), (Some(3), true));
        view.rows.insert(3, row("new", State::Success, Some((1, Some(9)))));
        assert_eq!(view.cursor(), Some(4));
        view.step_by(isize::MIN);
        assert_eq!(view.cursor(), Some(2));
        view.step_by(isize::MAX);
        assert_eq!(view.cursor(), Some(7));
        assert!(!view.choose(2) && view.choose(2) && !view.choose(1) && view.cursor() == Some(2));
        assert_eq!(RunView { id: 1, title: String::new(), rows: vec![row("ci", State::Failure, None)], at: None }.cursor(), None);
    }

    #[test]
    fn failed_reply_is_kept_with_its_text() {
        let mut github = Github::new(None, PathBuf::new());
        let (tx, rx) = std::sync::mpsc::channel();
        github.sending = Some(Sending { reply: reply(), text: "my\nwords".into(), body: "my\nwords\nsigned".into(), rx });
        assert!(!github.poll(false).sent && github.busy());
        tx.send(Err(Trouble::Offline)).unwrap();
        github.poll(false);
        assert!(github.sending().is_none());
        assert_eq!(github.unsent, Some((reply(), "not sent, can't reach github".into())));
        assert_eq!(github.drafts.get(&reply().key()).map(String::as_str), Some("my\nwords"));
    }

    #[test]
    fn jumps_between_errors_and_matches_wrap_around() {
        let line = |kind, text: &str| logs::Line { kind, number: 1, text: text.into() };
        use logs::Kind::*;
        let log = Log { lines: vec![line(Step, "a"), line(Plain, "x"), line(Error, "one x"), line(Plain, "y"), line(Fault, "two")] };
        let mut view = LogView { job: 1, name: String::new(), steps: Vec::new(), text: Text::Ready(log), find: None, mark: None, back: 0, want: None, rx: None };
        assert_eq!((view.jump(0, true, true), view.jump(0, true, true), view.jump(0, true, true)), (Some(2), Some(4), Some(2)));
        assert_eq!((view.jump(0, false, true), view.jump(0, true, false)), (Some(4), None));
        view.find = Some(Find { input: Edit::new("x".into(), false), typing: true, hits: Vec::new() });
        view.search();
        view.mark = None;
        assert_eq!((view.jump(0, true, false), view.jump(0, true, false), view.jump(0, false, false)), (Some(1), Some(2), Some(1)));
    }
}
