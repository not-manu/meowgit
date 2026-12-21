use std::path::PathBuf;

use crate::ci::{Ci, Row, Run};
use crate::gh::Trouble;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tab {
    Actions,
}

impl Tab {
    pub const ALL: [Tab; 1] = [Tab::Actions];

    pub fn name(self) -> &'static str {
        match self {
            Tab::Actions => "actions",
        }
    }

    pub fn next(self, forward: bool) -> Tab {
        let i = Tab::ALL.iter().position(|t| *t == self).unwrap_or(0);
        Tab::ALL[(i + if forward { 1 } else { Tab::ALL.len() - 1 }) % Tab::ALL.len()]
    }
}

pub struct RunView {
    pub title: String,
    pub rows: Vec<Option<Row>>,
}

pub struct Github {
    pub slug: Option<String>,
    pub ci: Ci,
    pub tab: Tab,
    pub run_sel: usize,
    pub run: Option<RunView>,
    pub login: bool,
}

impl Github {
    pub fn new(slug: Option<String>, dir: PathBuf) -> Self {
        Github { ci: Ci::new(slug.clone(), dir), slug, tab: Tab::Actions, run_sel: 0, run: None, login: false }
    }

    pub fn trouble(&self) -> Option<&Trouble> {
        match self.tab {
            Tab::Actions => self.ci.trouble.as_ref(),
        }
    }

    pub fn blocked(&self) -> Option<&Trouble> {
        self.trouble().filter(|t| !matches!(t, Trouble::Failed(_)))
    }

    pub fn len(&self) -> usize {
        match self.tab {
            _ if self.blocked().is_some() => 0,
            Tab::Actions => self.ci.runs.len(),
        }
    }

    pub fn sel(&self) -> usize {
        match self.tab {
            Tab::Actions => self.run_sel,
        }
    }

    pub fn select(&mut self, i: usize) -> bool {
        let i = i.min(self.len().saturating_sub(1));
        let sel = match self.tab {
            Tab::Actions => &mut self.run_sel,
        };
        std::mem::replace(sel, i) != i
    }

    pub fn selected_run(&self) -> Option<&Run> {
        self.ci.runs.get(self.run_sel)
    }

    pub fn load_view(&mut self) {
        match self.tab {
            Tab::Actions => {
                let run = self.selected_run().map(|r| (r.id, r.title.clone()));
                self.run = run.map(|(id, title)| RunView { title, rows: self.ci.rows(&[id], true) });
            }
        }
    }

    pub fn view_len(&self) -> usize {
        match self.tab {
            Tab::Actions => self.run.as_ref().map_or(0, |r| r.rows.len() + 2),
        }
    }

    pub fn refresh(&mut self, force: bool) {
        self.ci.refresh(force);
    }

    pub fn retry(&mut self) {
        self.ci.retry();
    }

    pub fn poll(&mut self) -> bool {
        let changed = self.ci.poll();
        self.run_sel = self.run_sel.min(self.ci.runs.len().saturating_sub(1));
        changed
    }

    pub fn fetching(&self) -> bool {
        self.ci.fetching()
    }

    pub fn busy(&self) -> bool {
        self.ci.busy()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ci::State;

    #[test]
    fn only_an_unusable_cli_hides_the_runs() {
        let mut github = Github::new(None, PathBuf::new());
        let run = |id| Run { id, sha: gix::ObjectId::null(gix::hash::Kind::Sha1), state: State::Success, workflow: String::new(), event: String::new(), branch: String::new(), created: 0, started: 0, updated: 0, title: format!("run {id}") };
        github.ci.runs.extend([run(1), run(2)]);
        assert!(github.select(5) && github.sel() == 1);
        github.ci.trouble = Some(Trouble::Failed("offline".into()));
        assert_eq!((github.len(), github.blocked()), (2, None));
        github.ci.trouble = Some(Trouble::Missing);
        assert_eq!((github.len(), github.blocked()), (0, Some(&Trouble::Missing)));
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
}
