use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use unicode_width::UnicodeWidthStr;

use crate::ci::State;
use crate::format::ago;
use crate::gh::{self, Fetch, Trouble};
use crate::markdown::{self, Fill, Ink, Row, Styled};
use crate::text::{one_line, unescape};

const REST: Duration = Duration::from_millis(150);
const MAX_DETAILS: usize = 24;
const MAX_FETCHES: usize = 3;

const ISSUES: &str = "query($owner:String!,$name:String!){repository(owner:$owner,name:$name){enabled:hasIssuesEnabled \
open:issues(states:OPEN,first:100,orderBy:{field:CREATED_AT,direction:DESC}){totalCount nodes{...t}} \
closed:issues(states:CLOSED,first:20,orderBy:{field:UPDATED_AT,direction:DESC}){nodes{...t}}}} \
fragment t on Issue{number title state createdAt closedAt updatedAt author{login} labels(first:10){nodes{name}}}";

const PRS: &str = "query($owner:String!,$name:String!){repository(owner:$owner,name:$name){\
open:pullRequests(states:OPEN,first:100,orderBy:{field:CREATED_AT,direction:DESC}){totalCount nodes{...t}} \
closed:pullRequests(states:[CLOSED,MERGED],first:20,orderBy:{field:UPDATED_AT,direction:DESC}){nodes{...t}}}} \
fragment t on PullRequest{number title state isDraft createdAt closedAt updatedAt author{login} headRefName baseRefName statusCheckRollup{state} labels(first:10){nodes{name}}}";

const LIST_JQ: &str = r#"def at: fromdateiso8601? // 0;
.data.repository | (["L", (.enabled != false), .open.totalCount] | @tsv),
((.open.nodes + .closed.nodes)[] | ["T", .number, .state, (.isDraft == true), (.createdAt|at), (.closedAt|at), (.updatedAt|at), .author.login // "ghost", .statusCheckRollup.state // "", .baseRefName // "", .headRefName // "", ([.labels.nodes[].name] | join("\u001f")), .title] | @tsv)"#;

const DETAIL: &str = "updatedAt body comments(last:100){totalCount nodes{author{login} createdAt body isMinimized minimizedReason}}";
const REVIEWS: &str = "additions deletions reviewDecision reviews(last:50){nodes{author{login} submittedAt state body comments{totalCount}}}";

const DETAIL_JQ: &str = r#"def at: fromdateiso8601? // 0;
.data.repository.item | (["D", (.updatedAt|at), .additions // 0, .deletions // 0, .reviewDecision // "", .comments.totalCount - (.comments.nodes|length), .body // ""] | @tsv),
(.comments.nodes[] | ["C", (.createdAt|at), .author.login // "ghost", (if .isMinimized then "hidden on github, " + ((.minimizedReason // "") | ascii_downcase) else "" end), "0", (if .isMinimized then "" else .body end)] | @tsv),
((.reviews.nodes // [])[] | ["C", (.submittedAt|at), .author.login // "ghost", .state, (.comments.totalCount|tostring), .body] | @tsv)"#;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Kind {
    Pr,
    Issue,
}

impl Kind {
    pub fn plural(self) -> &'static str {
        match self {
            Kind::Pr => "prs",
            Kind::Issue => "issues",
        }
    }

    pub fn command(self) -> &'static str {
        match self {
            Kind::Pr => "pr",
            Kind::Issue => "issue",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Phase {
    Open,
    Draft,
    Merged,
    Closed,
}

impl Phase {
    pub fn name(self) -> &'static str {
        match self {
            Phase::Open => "open",
            Phase::Draft => "draft",
            Phase::Merged => "merged",
            Phase::Closed => "closed",
        }
    }

    pub fn ink(self) -> Ink {
        match self {
            Phase::Open => Ink::Open,
            Phase::Merged => Ink::Merged,
            Phase::Draft | Phase::Closed => Ink::Dim,
        }
    }

    pub fn ended(self) -> bool {
        matches!(self, Phase::Merged | Phase::Closed)
    }
}

pub struct Thread {
    pub number: u64,
    pub phase: Phase,
    pub time: i64,
    pub author: String,
    pub check: Option<State>,
    pub title: String,
    updated: i64,
    base: String,
    head: String,
    labels: Vec<String>,
}

pub struct Comment {
    time: i64,
    author: String,
    note: String,
    body: String,
}

pub struct Detail {
    updated: i64,
    adds: u32,
    dels: u32,
    decision: &'static str,
    earlier: usize,
    body: String,
    comments: Vec<Comment>,
}

#[derive(Default)]
struct Page {
    number: u64,
    width: usize,
    rows: Vec<Row>,
}

pub struct Threads {
    pub kind: Kind,
    slug: Option<String>,
    dir: PathBuf,
    pub items: Vec<Thread>,
    pub sel: usize,
    pub loaded: bool,
    pub enabled: bool,
    pub unlisted: usize,
    pub trouble: Option<Trouble>,
    opened: bool,
    list_rx: Option<Fetch>,
    fetched: Option<Instant>,
    details: Vec<(u64, Detail)>,
    detail_rx: Vec<(u64, Fetch)>,
    failed: Option<(u64, Trouble)>,
    rest: Option<Instant>,
    page: Page,
    dirty: bool,
}

impl Threads {
    pub fn new(kind: Kind, slug: Option<String>, dir: PathBuf) -> Self {
        Threads {
            kind,
            slug,
            dir,
            items: Vec::new(),
            sel: 0,
            loaded: false,
            enabled: true,
            unlisted: 0,
            trouble: None,
            opened: false,
            list_rx: None,
            fetched: None,
            details: Vec::new(),
            detail_rx: Vec::new(),
            failed: None,
            rest: None,
            page: Page::default(),
            dirty: true,
        }
    }

    fn cache(&self) -> PathBuf {
        self.dir.join(format!("mg-{}", self.kind.plural()))
    }

    pub fn open(&mut self) {
        if !std::mem::replace(&mut self.opened, true)
            && let Ok(text) = std::fs::read_to_string(self.cache())
        {
            self.set_items(&text);
        }
        self.refresh(false);
    }

    pub fn selected(&self) -> Option<&Thread> {
        self.items.get(self.sel)
    }

    pub fn fetching(&self) -> bool {
        self.list_rx.is_some() || !self.detail_rx.is_empty()
    }

    pub fn busy(&self) -> bool {
        self.fetching() || self.rest.is_some()
    }

    pub fn refresh(&mut self, force: bool) {
        let Some(slug) = self.slug.as_deref().filter(|_| self.opened) else { return };
        let fresh = self.fetched.is_some_and(|t| t.elapsed() < Duration::from_secs(if force { 2 } else { 60 }));
        if self.list_rx.is_some() || fresh {
            return;
        }
        self.fetched = Some(Instant::now());
        self.list_rx = Some(gh::graphql(slug, if self.kind == Kind::Pr { PRS } else { ISSUES }, LIST_JQ));
        if force {
            self.failed = None;
            self.reload();
        }
    }

    pub fn retry(&mut self) {
        (self.trouble, self.list_rx, self.fetched) = (None, None, None);
        self.refresh(true);
    }

    pub fn reload(&mut self) {
        if let Some(number) = self.selected().map(|t| t.number)
            && let Some((_, detail)) = self.details.iter_mut().find(|(n, _)| *n == number)
        {
            detail.updated = 0;
        }
        self.load_view();
    }

    fn wanted(&self) -> Option<u64> {
        let thread = self.selected()?;
        let current = self.details.iter().any(|(n, d)| *n == thread.number && d.updated >= thread.updated);
        let asked = self.detail_rx.iter().any(|(n, _)| *n == thread.number) || self.failed.as_ref().is_some_and(|(n, _)| *n == thread.number);
        (!current && !asked).then_some(thread.number)
    }

    pub fn load_view(&mut self) {
        self.dirty = true;
        self.rest = self.wanted().map(|_| Instant::now() + REST);
    }

    fn fetch_detail(&mut self, number: u64) {
        let Some(slug) = self.slug.as_deref() else { return };
        let (field, more) = if self.kind == Kind::Pr { ("pullRequest", REVIEWS) } else { ("issue", "") };
        let query = format!("query($owner:String!,$name:String!){{repository(owner:$owner,name:$name){{item:{field}(number:{number}){{{DETAIL} {more}}}}}}}");
        self.detail_rx.push((number, gh::graphql(slug, &query, DETAIL_JQ)));
    }

    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        match self.list_rx.as_ref().map(Receiver::try_recv) {
            Some(Ok(result)) => {
                self.list_rx = None;
                self.trouble = match result {
                    Ok(text) if text.starts_with("L\t") => {
                        self.set_items(&text);
                        let _ = std::fs::write(self.cache(), &text);
                        None
                    }
                    Ok(_) => Some(Trouble::Failed(gh::UNREADABLE.into())),
                    Err(trouble) => Some(trouble),
                };
                changed = true;
            }
            Some(Err(TryRecvError::Disconnected)) => self.list_rx = None,
            _ => {}
        }
        let mut waiting = Vec::new();
        for (number, rx) in std::mem::take(&mut self.detail_rx) {
            let result = match rx.try_recv() {
                Err(TryRecvError::Empty) => {
                    waiting.push((number, rx));
                    continue;
                }
                Err(TryRecvError::Disconnected) => Err(Trouble::Failed("gh crashed".into())),
                Ok(result) => result.and_then(|text| parse_detail(&text).ok_or(Trouble::Failed(gh::UNREADABLE.into()))),
            };
            changed = true;
            match result {
                Ok(detail) => self.keep(number, detail),
                Err(trouble) => self.failed = Some((number, trouble)),
            }
        }
        self.detail_rx = waiting;
        if changed {
            self.load_view();
        }
        if self.rest.is_some_and(|t| Instant::now() >= t) && self.detail_rx.len() < MAX_FETCHES {
            self.rest = None;
            if let Some(number) = self.wanted() {
                self.fetch_detail(number);
            }
        }
        changed
    }

    fn keep(&mut self, number: u64, mut detail: Detail) {
        if let Some(thread) = self.items.iter().find(|t| t.number == number) {
            detail.updated = detail.updated.max(thread.updated);
        }
        self.details.retain(|(n, _)| *n != number);
        if self.details.len() >= MAX_DETAILS {
            self.details.remove(0);
        }
        self.details.push((number, detail));
        self.failed.take_if(|(n, _)| *n == number);
    }

    pub fn add_comment(&mut self, number: u64, body: &str) {
        if let Some((_, detail)) = self.details.iter_mut().find(|(n, _)| *n == number) {
            detail.comments.push(Comment { time: crate::ci::now(), author: "you".into(), note: String::new(), body: body.into() });
            detail.updated = 0;
        }
        self.load_view();
    }

    fn set_items(&mut self, text: &str) {
        let Some(head) = text.lines().next().map(|l| l.split('\t').collect::<Vec<_>>()).filter(|h| h[0] == "L") else { return };
        let selected = self.selected().map(|t| t.number);
        self.items = text.lines().filter_map(parse_thread).collect();
        self.enabled = head.get(1) != Some(&"false");
        let open = self.items.iter().filter(|t| !t.phase.ended()).count();
        self.unlisted = head.get(2).and_then(|n| n.parse::<usize>().ok()).unwrap_or(0).saturating_sub(open);
        self.sel = selected.and_then(|n| self.items.iter().position(|t| t.number == n)).unwrap_or(self.sel).min(self.items.len().saturating_sub(1));
        self.loaded = true;
    }

    pub fn rows(&self) -> &[Row] {
        &self.page.rows
    }

    pub fn lay_out(&mut self, width: usize, highlight: &mut dyn FnMut(&str, &str) -> Option<u64>) {
        let Some(thread) = self.items.get(self.sel) else { return self.page = Page::default() };
        if !std::mem::take(&mut self.dirty) && (self.page.number, self.page.width) == (thread.number, width) {
            return;
        }
        let detail = match self.details.iter().find(|(n, _)| *n == thread.number) {
            Some((_, detail)) => Ok(detail),
            None => Err(self.failed.as_ref().filter(|(n, _)| *n == thread.number).map(|(_, trouble)| trouble)),
        };
        self.page = Page { number: thread.number, width, rows: page(thread, detail, width, highlight) };
    }
}

fn page(thread: &Thread, detail: Result<&Detail, Option<&Trouble>>, width: usize, highlight: &mut dyn FnMut(&str, &str) -> Option<u64>) -> Vec<Row> {
    let margin = || vec![("  ".to_string(), Ink::Text)];
    let width = width.saturating_sub(1);
    let dim = |text: &str| Styled::of(text, Ink::Dim).rows(margin(), width);
    let mut title = Styled::of(&format!("#{} ", thread.number), Ink::Dim);
    title.push(&thread.title, Ink::Bold);
    let mut rows = title.rows(margin(), width);
    rows.push(Row::default());
    for parts in meta(thread, detail.ok()) {
        let mut line = Styled::default();
        for part in parts {
            if line.width() > 0 && 2 + line.width() + 5 + part.width() > width {
                rows.extend(std::mem::take(&mut line).rows(margin(), width));
            }
            if line.width() > 0 {
                line.push("  ·  ", Ink::Dim);
            }
            line.extend(&part);
        }
        if line.width() > 0 {
            rows.extend(line.rows(margin(), width));
        }
    }
    let mut line = Vec::new();
    for label in &thread.labels {
        let used: usize = line.iter().map(|(text, _): &(String, Ink)| text.width()).sum();
        if used > 0 && used + label.width() + 5 > width {
            rows.push(Row { spans: std::mem::take(&mut line), ..Row::default() });
        }
        line.extend([(if line.is_empty() { "  " } else { " " }.into(), Ink::Text), (format!(" {label} "), Ink::Label)]);
    }
    if !line.is_empty() {
        rows.push(Row { spans: line, ..Row::default() });
    }
    rows.push(Row::default());
    let detail = match detail {
        Ok(detail) => detail,
        Err(None) => {
            rows.extend(dim("loading the conversation"));
            return rows;
        }
        Err(Some(trouble)) => {
            rows.extend(dim(&format!("couldn't load the conversation, {}", trouble.why())));
            return rows;
        }
    };
    let mut body = |text: &str, rows: &mut Vec<Row>| {
        let lines = markdown::render(text, width.saturating_sub(2), highlight);
        let empty = lines.is_empty();
        rows.extend(lines.into_iter().map(|mut row| {
            if !row.is_blank() {
                row.spans.insert(0, ("  ".into(), Ink::Text));
            }
            row
        }));
        !empty
    };
    if !body(&detail.body, &mut rows) {
        rows.extend(dim("no description"));
    }
    if detail.earlier > 0 {
        rows.push(Row::default());
        rows.extend(dim(&format!("{} earlier comments are only on github", detail.earlier)));
    }
    for comment in &detail.comments {
        rows.push(Row::default());
        let mut head = Styled::of(&comment.author, Ink::Author);
        head.push(&format!("  {}", ago(comment.time)), Ink::Dim);
        if !comment.note.is_empty() {
            head.push(&format!("  ·  {}", comment.note), Ink::Dim);
        }
        rows.extend(head.rows(margin(), width).into_iter().map(|row| Row { fill: Fill::Head, ..row }));
        body(&comment.body, &mut rows);
    }
    rows
}

fn meta(thread: &Thread, detail: Option<&Detail>) -> [Vec<Styled>; 2] {
    let dim = |text: &str| Styled::of(text, Ink::Dim);
    let mut about = vec![Styled::of(thread.phase.name(), thread.phase.ink()), Styled::of(&thread.author, Ink::Author), dim(&ago(thread.time))];
    if let Some(state) = thread.check {
        let mut check = Styled::of(crate::ci::glyph(state), Ink::Check(state));
        check.push(match state {
            State::Success => " checks pass",
            State::Failure => " checks fail",
            _ => " checks running",
        }, Ink::Dim);
        about.push(check);
    }
    if thread.head.is_empty() {
        return [about, Vec::new()];
    }
    let mut change = vec![dim(&format!("{} ← {}", thread.base, thread.head))];
    if let Some(detail) = detail {
        about.extend(Some(dim(detail.decision)).filter(|d| d.width() > 0));
        let mut size = Styled::of(&format!("+{}", detail.adds), Ink::Added);
        size.push(&format!(" -{}", detail.dels), Ink::Removed);
        change.push(size);
    }
    [about, change]
}

fn parse_thread(line: &str) -> Option<Thread> {
    let f: Vec<&str> = line.splitn(13, '\t').collect();
    if f.len() < 13 || f[0] != "T" {
        return None;
    }
    let phase = match (f[2], f[3]) {
        ("MERGED", _) => Phase::Merged,
        ("CLOSED", _) => Phase::Closed,
        (_, "true") => Phase::Draft,
        _ => Phase::Open,
    };
    let time = |field: &str| field.parse::<i64>().unwrap_or(0);
    Some(Thread {
        number: f[1].parse().ok()?,
        phase,
        time: time(if phase.ended() { f[5] } else { f[4] }),
        updated: time(f[6]),
        author: one_line(f[7]),
        check: match f[8] {
            "SUCCESS" => Some(State::Success),
            "FAILURE" | "ERROR" => Some(State::Failure),
            "PENDING" | "EXPECTED" => Some(State::Running),
            _ => None,
        },
        base: one_line(f[9]),
        head: one_line(f[10]),
        labels: f[11].split('\u{1f}').filter(|l| !l.is_empty()).map(one_line).collect(),
        title: one_line(f[12]),
    })
}

fn parse_detail(text: &str) -> Option<Detail> {
    let mut lines = text.lines();
    let f: Vec<&str> = lines.next()?.splitn(7, '\t').collect();
    if f.len() < 7 || f[0] != "D" {
        return None;
    }
    let mut comments: Vec<Comment> = lines.filter_map(parse_comment).collect();
    comments.sort_by_key(|c| c.time);
    Some(Detail {
        updated: f[1].parse().unwrap_or(0),
        adds: f[2].parse().unwrap_or(0),
        dels: f[3].parse().unwrap_or(0),
        decision: match f[4] {
            "APPROVED" => "approved",
            "CHANGES_REQUESTED" => "changes requested",
            "REVIEW_REQUIRED" => "needs a review",
            _ => "",
        },
        earlier: f[5].parse().unwrap_or(0),
        body: unescape(f[6]),
        comments,
    })
}

fn parse_comment(line: &str) -> Option<Comment> {
    let f: Vec<&str> = line.splitn(6, '\t').collect();
    if f.len() < 6 || f[0] != "C" || f[3] == "PENDING" {
        return None;
    }
    let (inline, body) = (f[4].parse::<usize>().unwrap_or(0), unescape(f[5]));
    if f[3] == "COMMENTED" && inline == 0 && body.trim().is_empty() {
        return None;
    }
    let verdict = match f[3] {
        "APPROVED" => "approved",
        "CHANGES_REQUESTED" => "requested changes",
        "DISMISSED" => "review dismissed",
        "COMMENTED" => "reviewed",
        other => other.trim_end_matches(", "),
    };
    let note = match inline {
        0 => verdict.to_string(),
        1 => format!("{verdict}, 1 comment on the code"),
        n => format!("{verdict}, {n} comments on the code"),
    };
    Some(Comment { time: f[1].parse().unwrap_or(0), author: one_line(f[2]), note, body })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    const LIST: &str = "L\ttrue\t140\n\
T\t12\tOPEN\ttrue\t100\t0\t300\tada\tFAILURE\tmain\tfix\tbug\u{1f}help wanted\tfix\\tthe thing ❤️\n\
T\t11\tOPEN\tfalse\t90\t0\t200\tbob\t\tmain\tx\t\tsecond\n\
T\t9\tMERGED\tfalse\t50\t95\t200\tghost\tSUCCESS\tmain\ty\t\tdone\n";
    const BODY: &str = "D\t300\t12\t3\tAPPROVED\t0\thello <!-- hidden -->\\n\\n- one\n\
C\t30\tcat\tCOMMENTED\t0\t\n\
C\t20\tbob\tAPPROVED\t2\tnice\n\
C\t10\tcat\t\t0\tfirst!\n";

    fn threads(name: &str) -> Threads {
        let dir = std::env::temp_dir().join(format!("mg-threads-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Threads { opened: true, ..Threads::new(Kind::Pr, None, dir) }
    }

    fn answer(result: Result<&str, Trouble>) -> Fetch {
        let (tx, rx) = channel();
        tx.send(result.map(String::from)).unwrap();
        rx
    }

    fn shown(t: &mut Threads) -> String {
        t.lay_out(200, &mut |_, _| None);
        t.rows().iter().map(|r| r.spans.iter().map(|(s, _)| s.as_str()).collect::<String>() + "\n").collect()
    }

    #[test]
    fn list_is_parsed_cached_and_kept_through_trouble() {
        let mut t = threads("list");
        t.list_rx = Some(answer(Ok(LIST)));
        assert!(t.poll() && t.loaded && t.enabled);
        assert_eq!(t.items.iter().map(|i| (i.number, i.phase, i.time, i.check)).collect::<Vec<_>>(), [
            (12, Phase::Draft, 100, Some(State::Failure)),
            (11, Phase::Open, 90, None),
            (9, Phase::Merged, 95, Some(State::Success)),
        ]);
        assert_eq!((t.unlisted, t.items[0].title.as_str(), t.items[0].labels.len()), (138, "fix the thing ❤️", 2));
        t.sel = 1;
        for (bad, trouble) in [(Ok("{\"data\": nu"), Trouble::Failed(gh::UNREADABLE.into())), (Ok(""), Trouble::Failed(gh::UNREADABLE.into())), (Err(Trouble::Offline), Trouble::Offline)] {
            t.list_rx = Some(answer(bad));
            assert!(t.poll());
            assert_eq!((t.items.len(), t.trouble.as_ref()), (3, Some(&trouble)));
        }
        let mut again = Threads { opened: false, ..Threads::new(Kind::Pr, None, t.dir.clone()) };
        again.open();
        assert_eq!((again.items.len(), again.loaded), (3, true));
        t.list_rx = Some(answer(Ok(&LIST.replace("T\t12\t", "T\t13\t").replacen("T\t13", "T\t14\tOPEN\tfalse\t1\t0\t1\ta\t\tm\tz\t\tnew\nT\t13", 1))));
        t.poll();
        assert_eq!(t.selected().unwrap().number, 11);
        std::fs::remove_dir_all(&t.dir).unwrap();
    }

    #[test]
    fn only_a_resting_selection_is_fetched() {
        let mut t = threads("rest");
        t.set_items(LIST);
        for sel in [0, 1, 2, 1] {
            t.sel = sel;
            t.load_view();
            t.poll();
            assert!(t.detail_rx.is_empty() && t.busy());
        }
        assert_eq!(t.wanted(), Some(11));
        t.keep(11, parse_detail(BODY).unwrap());
        t.load_view();
        assert!(t.wanted().is_none() && !t.busy());
        t.reload();
        assert_eq!(t.wanted(), Some(11));
        t.failed = Some((11, Trouble::Offline));
        assert!(t.wanted().is_none());
        for number in 100..200 {
            t.keep(number, parse_detail(BODY).unwrap());
        }
        assert_eq!(t.details.len(), MAX_DETAILS);
        std::fs::remove_dir_all(&t.dir).unwrap();
    }

    #[test]
    fn page_shows_the_conversation_in_order() {
        let mut t = threads("page");
        t.set_items(LIST);
        let before = shown(&mut t);
        assert!(before.contains("loading the conversation") && before.contains(" bug   help wanted "));
        t.detail_rx.push((12, answer(Ok(BODY))));
        assert!(t.poll());
        let page = shown(&mut t);
        assert!(page.lines().zip(before.lines()).take(5).all(|(new, old)| new.starts_with(old)), "{before}{page}");
        assert!(page.contains("✗ checks fail  ·  approved\n  main ← fix  ·  +12 -3\n"), "{page}");
        assert!(page.contains("  hello\n\n  - one\n") && !page.contains("hidden"), "{page}");
        let at = |text: &str| page.find(text).unwrap_or_else(|| panic!("{text} not in {page}"));
        assert!(at("  - one") < at("  first!") && at("  first!") < at("approved, 2 comments on the code") && at("  nice") > at("bob"));
        assert_eq!(page.matches("  cat  ").count(), 1);
        t.add_comment(12, "my **reply**");
        assert!(shown(&mut t).ends_with("  my reply\n") && t.wanted() == Some(12));
        std::fs::remove_dir_all(&t.dir).unwrap();
    }

    #[test]
    fn failed_and_unreadable_conversations_say_so() {
        let mut t = threads("failed");
        t.set_items(LIST);
        for (bad, text) in [(Err(Trouble::Offline), "can't reach github"), (Ok("nonsense"), gh::UNREADABLE)] {
            t.detail_rx.push((12, answer(bad)));
            t.poll();
            assert!(shown(&mut t).contains(text) && !t.busy());
        }
        t.sel = 1;
        t.load_view();
        assert!(shown(&mut t).contains("loading the conversation"));
        std::fs::remove_dir_all(&t.dir).unwrap();
    }

    #[test]
    fn disabled_issues_are_told_apart_from_none() {
        let mut t = threads("disabled");
        t.list_rx = Some(answer(Ok("L\tfalse\t0\n")));
        t.poll();
        assert!(t.loaded && !t.enabled && t.items.is_empty());
        t.list_rx = Some(answer(Ok("L\ttrue\t0\n")));
        t.poll();
        assert!(t.enabled);
        std::fs::remove_dir_all(&t.dir).unwrap();
    }
}
