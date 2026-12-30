use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};

use crate::ci::{Ci, Place, Row, Run, State, Step};
use crate::edit::Edit;
use crate::gh::Trouble;
use crate::logs::{self, Log, News};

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

pub struct Polled {
    pub ci: bool,
    pub log: bool,
}

pub struct Github {
    pub slug: Option<String>,
    pub ci: Ci,
    pub run_sel: usize,
    pub run: Option<RunView>,
    pub log: Option<LogView>,
    pub login: bool,
    dir: PathBuf,
}

impl Github {
    pub fn new(slug: Option<String>, dir: PathBuf) -> Self {
        Github {
            ci: Ci::new(slug.clone(), dir.clone()),
            slug,
            dir,
            run_sel: 0,
            run: None,
            log: None,
            login: false,
        }
    }

    pub fn trouble(&self) -> Option<&Trouble> {
        self.ci.trouble.as_ref()
    }

    pub fn blocked(&self) -> Option<&Trouble> {
        self.trouble().filter(|t| t.blocks())
    }

    pub fn len(&self) -> usize {
        if self.blocked().is_some() { 0 } else { self.ci.runs.len() }
    }

    pub fn sel(&self) -> usize {
        self.run_sel
    }

    pub fn select(&mut self, i: usize) -> bool {
        let i = i.min(self.len().saturating_sub(1));
        let changed = std::mem::replace(&mut self.run_sel, i) != i;
        if changed {
            self.log = None;
        }
        changed
    }

    pub fn selected_run(&self) -> Option<&Run> {
        self.ci.runs.get(self.run_sel)
    }

    pub fn load_view(&mut self) {
        let run = self.selected_run().map(|r| (r.id, r.title.clone()));
        self.run = run.map(|(id, title)| {
            let at = self.run.as_ref().filter(|r| r.id == id).and_then(|r| r.at);
            RunView { id, title, rows: self.ci.rows(&[id], true), at }
        });
    }

    pub fn view_len(&self) -> usize {
        match &self.log {
            Some(log) => log.len(),
            None => self.run.as_ref().map_or(0, |r| r.rows.len() + 2),
        }
    }

    pub fn open_log(&mut self, back: usize) -> Result<(), &'static str> {
        let (Some(slug), Some(run)) = (self.slug.clone(), &self.run) else { return Err("no run selected") };
        let Some(place) = run.place() else {
            let state = self.selected_run().map_or(State::Skipped, |r| r.state);
            let none = self.ci.jobs(run.id, true).is_some_and(|jobs| jobs.is_empty());
            return Err(match self.ci.jobs_failed(run.id) {
                true => "couldn't load the jobs of this run",
                false if none => state.no_jobs(),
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
    }

    pub fn retry(&mut self) {
        self.ci.retry();
    }

    pub fn poll(&mut self, reading: bool) -> Polled {
        let run = self.selected_run().filter(|_| reading || self.run_sel > 0).map(|r| r.id);
        let ci = self.ci.poll();
        self.follow(run);
        Polled { ci, log: self.log.as_mut().is_some_and(LogView::poll) }
    }

    fn follow(&mut self, run: Option<u64>) {
        let place = run.and_then(|id| self.ci.runs.iter().position(|r| r.id == id));
        self.run_sel = place.unwrap_or(self.run_sel).min(self.ci.runs.len().saturating_sub(1));
    }

    pub fn fetching(&self) -> bool {
        self.ci.fetching()
    }

    pub fn busy(&self) -> bool {
        self.ci.busy() || self.log.as_ref().is_some_and(|l| l.rx.is_some())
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
