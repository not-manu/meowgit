use std::collections::HashSet;
use std::io::{BufWriter, Read};
use std::ops::Range;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use gix::bstr::{BStr, ByteSlice};
use gix::filter::plumbing::pipeline::{CrlfRoundTripCheck, convert::ToGitOutcome};
use gix::index::entry::{Flags, Mode, Stage, Stat};
use gix::objs::FindExt;
use gix::worktree::stack::state::attributes::Source;

use super::{Change, Content, Kind, Repo, mode};
use crate::diff::{self, DiffLine};

const LOCK_WAIT: Duration = Duration::from_millis(500);

#[derive(Clone)]
pub struct Patch {
    pub change: Change,
    pub staged: bool,
    pub base: Option<Entry>,
    pub lines: Vec<DiffLine>,
    pub chosen: Range<usize>,
}

pub enum IndexOp {
    Stage(Vec<String>),
    Unstage(Vec<String>),
    Edit(IndexEdit),
    Check,
}

pub type Entry = (gix::ObjectId, Mode);
type NewEntry<'a> = (&'a str, Option<(Stat, gix::ObjectId, Mode)>);

#[derive(Clone)]
pub struct IndexEdit {
    path: String,
    from: Option<Entry>,
    to: Option<(Vec<u8>, Mode)>,
    pub origin: Vec<(usize, usize)>,
}

impl IndexEdit {
    pub fn data(&self) -> &[u8] {
        self.to.as_ref().map_or(&[], |(data, _)| data)
    }
}

pub(super) enum Held {
    Head,
    Worktree,
    Entry(Option<(Vec<u8>, Mode)>),
}

pub(super) struct Base {
    entry: Option<Entry>,
    whole: bool,
    seen: Option<gix::ObjectId>,
}

pub(super) struct Filters {
    pipeline: gix::filter::plumbing::Pipeline,
    attributes: gix::worktree::Stack,
}

#[derive(PartialEq)]
pub(super) struct Side {
    pub(super) content: Content,
    mode: Option<Mode>,
}

impl Side {
    const MISSING: Side = Side { content: Content::Missing, mode: None };

    fn text(&self) -> &[u8] {
        if let Content::Data(data) = &self.content { data } else { &[] }
    }
}

fn is_link(mode: Option<Mode>) -> bool {
    mode == Some(Mode::SYMLINK)
}

fn key(path: &str) -> &BStr {
    path.as_bytes().as_bstr()
}

fn name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn parents(path: &BStr) -> impl Iterator<Item = &BStr> {
    path.find_iter(b"/").map(|i| path[..i].as_bstr())
}

impl Repo {
    pub fn run(&mut self, op: &IndexOp) -> Result<()> {
        match op {
            IndexOp::Stage(paths) => self.stage(&paths.iter().map(String::as_str).collect::<Vec<_>>()),
            IndexOp::Unstage(paths) => self.unstage(&paths.iter().map(String::as_str).collect::<Vec<_>>()),
            IndexOp::Edit(edit) => self.write_entry(edit),
            IndexOp::Check => Ok(()),
        }
    }

    pub fn hold(&mut self, op: &IndexOp) {
        match op {
            IndexOp::Stage(paths) => self.held.extend(paths.iter().map(|p| (p.clone(), Held::Worktree))),
            IndexOp::Unstage(paths) => self.held.extend(paths.iter().map(|p| (p.clone(), Held::Head))),
            IndexOp::Edit(edit) => _ = self.held.insert(edit.path.clone(), Held::Entry(edit.to.clone())),
            IndexOp::Check => {}
        }
    }

    pub fn settle(&mut self, index: gix::worktree::Index) {
        self.held.clear();
        self.filters.take();
        self.index = index;
        for (path, base) in &mut self.bases {
            base.seen = self.index.entry_by_path(key(path)).map(|e| e.id);
        }
    }

    pub fn remember(&mut self, change: &Change) {
        if self.bases.get(&change.path).is_none_or(|b| b.whole) {
            let entry = change.staged.and_then(|_| self.index_entry(&change.path).ok()?);
            self.bases.insert(change.path.clone(), Base { entry, whole: false, seen: None });
        }
    }

    pub fn set_whole(&mut self, path: &str, whole: bool) {
        if let Some(base) = self.bases.get_mut(path) {
            base.whole = whole;
        }
    }

    pub fn forget(&mut self, path: &str) {
        self.bases.remove(path);
    }

    pub fn forget_stale(&mut self, changes: &[Change]) {
        let staged = |path: &String| changes.binary_search_by(|c| c.path.cmp(path)).is_ok_and(|i| changes[i].staged.is_some());
        self.bases.retain(|path, base| staged(path) && base.seen == self.index.entry_by_path(key(path)).map(|e| e.id));
    }

    pub fn base(&self, path: &str) -> Option<Entry> {
        self.bases.get(path)?.entry
    }

    pub fn base_data(&self, path: &str) -> Option<(Entry, Vec<u8>)> {
        let base = self.base(path)?;
        match self.blob(Some(base.0)) {
            Content::Data(data) => Some((base, data)),
            _ => None,
        }
    }

    pub fn rewind(&self, path: &str) -> Option<IndexEdit> {
        let (base, data) = self.base_data(path)?;
        let from = self.index_entry(path).ok()?;
        (from != Some(base)).then(|| IndexEdit { path: path.into(), from, to: Some((data, base.1)), origin: Vec::new() })
    }

    pub fn index(&self) -> gix::worktree::Index {
        self.index.clone()
    }

    pub fn stage(&mut self, paths: &[&str]) -> Result<()> {
        let (mut pipeline, _) = self.repo.filter_pipeline(None)?;
        let mut objects = Vec::with_capacity(paths.len());
        for path in paths {
            let obj = pipeline.worktree_file_to_object(key(path), &self.index)?;
            let entry = match obj {
                Some((id, kind, _)) => {
                    let md = gix::index::fs::Metadata::from_path_no_follow(&self.workdir().join(path))?;
                    Some((Stat::from_fs(&md)?, id, mode(kind)))
                }
                None => None,
            };
            objects.push((*path, entry));
        }
        drop(pipeline);
        self.replace(objects)
    }

    pub fn unstage(&mut self, paths: &[&str]) -> Result<()> {
        let objects = paths.iter().map(|path| (*path, self.head_entry(path).map(|(id, mode)| (Stat::default(), id, mode)))).collect();
        self.replace(objects)
    }

    fn write_entry(&mut self, edit: &IndexEdit) -> Result<()> {
        let to = match &edit.to {
            Some((data, mode)) => Some((Stat::default(), self.repo.write_blob(data)?.detach(), *mode)),
            None => None,
        };
        self.edit_index(|index| {
            if entry(index, &edit.path)? != edit.from {
                bail!("{} was staged somewhere else, nothing done", name(&edit.path));
            }
            put(index, &[(&edit.path, to)]);
            Ok(())
        })
    }

    fn replace(&mut self, objects: Vec<NewEntry>) -> Result<()> {
        self.edit_index(|index| {
            put(index, &objects);
            Ok(())
        })
    }

    fn edit_index(&mut self, edit: impl FnOnce(&mut gix::index::File) -> Result<()>) -> Result<()> {
        use gix::lock::acquire::Fail;
        let lock = gix::lock::File::acquire_to_update_resource(self.repo.index_path(), Fail::AfterDurationWithBackoff(LOCK_WAIT), None, Default::default());
        let mut out = BufWriter::with_capacity(1 << 16, lock.map_err(|_| anyhow!("another git command is using the index, nothing done"))?);
        let mut index = self.fresh_index()?.into_owned_or_cloned();
        edit(&mut index)?;
        index.write_to(&mut out, Default::default())?;
        out.into_inner().map_err(|e| e.into_error())?.commit().map_err(|e| e.error)?;
        self.index = self.fresh_index()?;
        self.filters.take();
        Ok(())
    }

    fn head_entry(&self, path: &str) -> Option<Entry> {
        let entry = self.repo.head_tree().ok()?.lookup_entry_by_path(path).ok()?.filter(|e| !e.mode().is_tree())?;
        Some((entry.object_id(), mode(entry.mode().kind())))
    }

    fn stored(&self, entry: Option<Entry>) -> Side {
        entry.map_or(Side::MISSING, |(id, mode)| Side { content: self.blob(Some(id)), mode: Some(mode) })
    }

    pub(super) fn index_side(&self, path: &str) -> Side {
        match self.held.get(path) {
            Some(Held::Head) => self.stored(self.head_entry(path)),
            Some(Held::Worktree) => self.worktree_side(path),
            Some(Held::Entry(Some((data, mode)))) => Side { content: Content::Data(data.clone()), mode: Some(*mode) },
            Some(Held::Entry(None)) => Side::MISSING,
            None => self.stored(self.index.entry_by_path(key(path)).map(|e| (e.id, e.mode))),
        }
    }

    fn index_entry(&self, path: &str) -> Result<Option<Entry>> {
        match self.held.get(path) {
            Some(Held::Head) => Ok(self.head_entry(path)),
            Some(_) => match self.index_side(path) {
                Side { content: Content::Data(data), mode: Some(mode) } => Ok(Some((gix::objs::compute_hash(self.repo.object_hash(), gix::objs::Kind::Blob, &data)?, mode))),
                _ => Ok(None),
            },
            None => entry(&self.index, path),
        }
    }

    fn worktree_side(&self, path: &str) -> Side {
        let full = self.workdir().join(path);
        let Ok(md) = std::fs::symlink_metadata(&full) else { return Side::MISSING };
        if md.is_symlink() {
            let target = std::fs::read_link(&full).map(|t| t.to_string_lossy().into_owned().into_bytes());
            return target.map_or(Side::MISSING, |t| Side { content: Content::Data(t), mode: Some(Mode::SYMLINK) });
        }
        if !md.is_file() {
            return Side::MISSING;
        }
        let mode = if self.repo.filesystem_options().is_ok_and(|fs| !fs.executable_bit) {
            self.index.entry_by_path(key(path)).map_or(Mode::FILE, |e| e.mode)
        } else if md.permissions().mode() & 0o100 != 0 {
            Mode::FILE_EXECUTABLE
        } else {
            Mode::FILE
        };
        let content = if md.len() > super::MAX_BLOB {
            Content::Large(md.len())
        } else {
            match std::fs::read(&full) {
                Ok(raw) => Content::Data(self.shown_form(path, raw)),
                Err(_) => return Side::MISSING,
            }
        };
        Side { content, mode: Some(mode) }
    }

    fn both(&self, change: &Change, staged: bool) -> (Side, Side) {
        let path = change.path.as_str();
        if staged {
            (self.stored(self.head_entry(change.from.as_deref().unwrap_or(path))), self.index_side(path))
        } else {
            (self.index_side(path), self.worktree_side(path))
        }
    }

    pub fn sides(&self, change: &Change, staged: bool) -> (Content, Content) {
        let (old, new) = self.both(change, staged);
        (old.content, new.content)
    }

    fn filters(&self, drivers: bool) -> Result<Filters> {
        let mut options = gix::filter::Pipeline::options(&self.repo)?;
        let mut context = Default::default();
        if drivers {
            context = self.repo.command_context()?;
        } else {
            options.drivers.clear();
            options.crlf_roundtrip_check = CrlfRoundTripCheck::Skip;
        }
        Ok(Filters {
            pipeline: gix::filter::plumbing::Pipeline::new(context, self.repo.object_hash(), options),
            attributes: self.repo.attributes_only(&self.index, Source::WorktreeThenIdMapping)?.detach(),
        })
    }

    fn shown_form(&self, path: &str, raw: Vec<u8>) -> Vec<u8> {
        let mut cache = self.filters.borrow_mut();
        if cache.is_none() {
            *cache = self.filters(false).ok();
        }
        cache.as_mut().and_then(|filters| self.to_git(filters, path, &raw).ok().flatten()).unwrap_or(raw)
    }

    fn to_git(&self, filters: &mut Filters, path: &str, raw: &[u8]) -> Result<Option<Vec<u8>>> {
        let attributes = filters.attributes.at_path(Path::new(path), None, &self.repo.objects)?;
        let mut stored = |buf: &mut Vec<u8>| -> gix::Result<Option<()>> {
            let Some(entry) = self.index.entry_by_path(key(path)) else { return Ok(None) };
            Ok(self.repo.objects.find_blob(&entry.id, buf).ok().map(|_| ()))
        };
        let outcome = filters.pipeline.convert_to_git(raw, Path::new(path), &mut |_, out| _ = attributes.matching_attributes(out), &mut stored)?;
        Ok(match outcome {
            ToGitOutcome::Unchanged(_) => None,
            ToGitOutcome::Buffer(data) => Some(data.to_vec()),
            ToGitOutcome::Process(mut read) => {
                let mut data = Vec::new();
                read.read_to_end(&mut data)?;
                Some(data)
            }
        })
    }

    fn to_worktree(&self, filters: &mut Filters, path: &str, data: &[u8]) -> Result<Vec<u8>> {
        let attributes = filters.attributes.at_path(Path::new(path), None, &self.repo.objects)?;
        let mut raw = Vec::new();
        filters.pipeline.convert_to_worktree(data, key(path), &mut |_, out| _ = attributes.matching_attributes(out), Default::default())?.read_to_end(&mut raw)?;
        Ok(raw)
    }

    fn check_filters(&self, path: &str, shown: &[u8], both_ways: bool) -> Result<Filters> {
        let mut filters = self.filters(true)?;
        let full = self.workdir().join(path);
        if full.symlink_metadata().is_ok_and(|md| md.is_file()) {
            let raw = std::fs::read(&full)?;
            let data = self.to_git(&mut filters, path, &raw)?;
            let data = data.as_deref().unwrap_or(&raw);
            if data != shown || (both_ways && self.to_worktree(&mut filters, path, data)? != raw) {
                bail!("git converts {} (filter or line endings), use the file list", name(path));
            }
        }
        Ok(filters)
    }

    fn check(&self, patch: &Patch) -> Result<(Side, Side)> {
        let path = &patch.change.path;
        if patch.change.unstaged == Some(Kind::Conflict) {
            bail!("{} has conflicts, resolve them first", name(path));
        }
        let (old, new) = self.both(&patch.change, patch.staged);
        let old = patch.base.map_or(old, |base| self.stored(Some(base)));
        if old.mode.is_some() && new.mode.is_some() && is_link(old.mode) != is_link(new.mode) {
            bail!("{} changed its type, use the file list", name(path));
        }
        let mut now = Vec::new();
        diff::lines(old.text(), new.text(), patch.lines.first().map_or(0, |l| l.file), &mut now);
        if now != patch.lines || matches!((&old.content, &new.content), (Content::Large(_), _) | (_, Content::Large(_))) {
            bail!("{} changed in the meantime, nothing done", name(path));
        }
        let left_out = |(i, l): (usize, &DiffLine)| l.kind.is_change() && !patch.chosen.contains(&i);
        if (is_link(old.mode) || is_link(new.mode)) && patch.lines.iter().enumerate().any(left_out) {
            bail!("{} is a link, it only goes as a whole", name(path));
        }
        Ok((old, new))
    }

    pub fn verify(&self, patch: &Patch) -> Result<()> {
        self.check(patch).map(|_| ())
    }

    pub fn index_edit(&self, patch: &Patch) -> Result<IndexEdit> {
        let (old, new) = self.check(patch)?;
        let path = &patch.change.path;
        if !patch.staged {
            self.check_filters(path, new.text(), false)?;
        }
        let mix = diff::mix(old.text(), new.text(), &patch.lines, &patch.chosen, !patch.staged);
        let (index, other) = if patch.staged { (&new, &old) } else { (&old, &new) };
        let gone = other.mode.is_none() && mix.data.is_empty();
        let to = index.mode.or(other.mode).filter(|_| !gone).map(|mode| (mix.data, mode));
        Ok(IndexEdit { path: path.clone(), from: self.index_entry(path)?, to, origin: mix.origin })
    }

    pub fn discard_lines(&mut self, patch: &Patch) -> Result<()> {
        let path = patch.change.path.as_str();
        let (old, new) = self.check(patch)?;
        if !patch.staged {
            let data = diff::mix(old.text(), new.text(), &patch.lines, &patch.chosen, false).data;
            let data = (old.mode.is_some() || !data.is_empty()).then_some(data);
            let raw = self.raw_form(path, new.text(), data, new.mode.or(old.mode))?;
            return self.write_file(path, raw, new.mode.or(old.mode));
        }
        let (edit, here) = (self.index_edit(patch)?, self.worktree_side(path));
        let data = edit.to.as_ref().map(|(data, _)| data.clone());
        let data = if here.content == new.content {
            data
        } else {
            let carried = here.mode.and(new.mode).and_then(|_| diff::carry(new.text(), edit.data(), &edit.origin, here.text()));
            Some(carried.with_context(|| format!("{} has newer unstaged edits there, discard those first", name(path)))?)
        };
        let mode = here.mode.or(edit.to.as_ref().map(|(_, mode)| *mode));
        let raw = self.raw_form(path, here.text(), data, mode)?;
        self.write_entry(&edit)?;
        self.write_file(path, raw, mode)
    }

    fn raw_form(&self, path: &str, shown: &[u8], data: Option<Vec<u8>>, mode: Option<Mode>) -> Result<Option<Vec<u8>>> {
        match data {
            Some(data) if !is_link(mode) => self.to_worktree(&mut self.check_filters(path, shown, true)?, path, &data).map(Some),
            data => Ok(data),
        }
    }

    fn write_file(&self, path: &str, raw: Option<Vec<u8>>, mode: Option<Mode>) -> Result<()> {
        let root = self.workdir();
        let (full, dir) = (root.join(path), root.join(path.rsplit_once('/').map_or("", |(dir, _)| dir)));
        if parents(key(path)).any(|p| root.join(p.to_path_lossy()).is_symlink()) {
            bail!("{} is behind a link, nothing done", name(path));
        }
        let Some(raw) = raw else { return Ok(std::fs::remove_file(full)?) };
        std::fs::create_dir_all(&dir)?;
        let temp = dir.join(format!(".mg-{}", std::process::id()));
        let write = || -> std::io::Result<()> {
            if is_link(mode) {
                std::os::unix::fs::symlink(raw.to_os_str().map_err(std::io::Error::other)?, &temp)?;
            } else {
                let bits = if mode == Some(Mode::FILE_EXECUTABLE) { 0o777 } else { 0o666 };
                let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(bits).open(&temp)?;
                std::io::Write::write_all(&mut file, &raw)?;
                if let Ok(md) = full.symlink_metadata() {
                    file.set_permissions(md.permissions())?;
                }
            }
            std::fs::rename(&temp, &full)
        };
        write().inspect_err(|_| _ = std::fs::remove_file(&temp)).with_context(|| format!("can't write {}", name(path)))
    }

    pub fn recheck(&self, change: &Change) -> Change {
        let intent = change.staged.is_none() && change.unstaged == Some(Kind::Added) && !self.held.contains_key(&change.path);
        if intent {
            return change.clone();
        }
        let kind = |(old, new): (Side, Side), appeared: Kind| match (old.mode, new.mode) {
            (None, None) => None,
            (None, Some(_)) => Some(appeared),
            (Some(_), None) => Some(Kind::Deleted),
            _ if old == new => None,
            _ if is_link(old.mode) != is_link(new.mode) => Some(Kind::TypeChange),
            _ => Some(Kind::Modified),
        };
        let staged = if change.from.is_some() { change.staged } else { kind(self.both(change, true), Kind::Added) };
        Change { staged, unstaged: kind(self.both(change, false), Kind::Untracked), ..change.clone() }
    }
}

fn entry(index: &gix::index::State, path: &str) -> Result<Option<Entry>> {
    let Some(range) = index.entry_range(key(path)) else { return Ok(None) };
    match &index.entries()[range] {
        [e] if e.stage() == Stage::Unconflicted => Ok(Some((e.id, e.mode))),
        _ => bail!("{} has conflicts, resolve them first", name(path)),
    }
}

fn put(index: &mut gix::index::File, objects: &[NewEntry]) {
    let added: HashSet<&BStr> = objects.iter().filter(|(_, e)| e.is_some()).map(|(p, _)| key(p)).collect();
    let gone: HashSet<&BStr> = objects.iter().map(|(p, _)| key(p)).chain(added.iter().flat_map(|p| parents(p))).collect();
    index.remove_entries(|_, path, _| gone.contains(path) || parents(path).any(|dir| added.contains(dir)));
    for (path, entry) in objects {
        if let Some((stat, id, mode)) = entry {
            index.dangerously_push_entry(*stat, *id, Flags::empty(), *mode, key(path));
        }
    }
    index.sort_entries();
}

#[cfg(test)]
mod tests {
    use super::super::tests::Fixture;
    use super::*;
    use crate::diff::{LineKind, hunk_at, next_hunk};

    type Pick<'a> = &'a dyn Fn(&[DiffLine]) -> Range<usize>;

    fn run(f: &Fixture, args: &[&str], index: Option<&Path>, input: &[u8]) -> Result<Vec<u8>> {
        let mut command = std::process::Command::new("git");
        command.arg("-C").arg(&f.dir).args(["-c", "core.safecrlf=false"]).args(args).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
        if let Some(index) = index {
            command.env("GIT_INDEX_FILE", index);
        }
        let mut child = command.spawn()?;
        std::io::Write::write_all(&mut child.stdin.take().unwrap(), input)?;
        let out = child.wait_with_output()?;
        if !out.status.success() {
            bail!("git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        }
        Ok(out.stdout)
    }

    fn output(f: &Fixture, args: &[&str]) -> String {
        String::from_utf8(run(f, args, None, b"").unwrap()).unwrap()
    }

    fn reopen(f: &mut Fixture) {
        f.repo = Repo::with(gix::open(&f.dir).unwrap());
    }

    fn change(f: &mut Fixture, path: &str) -> Change {
        f.repo.status(|_| ()).unwrap().into_iter().find(|c| c.path == path).unwrap_or_else(|| panic!("{path} has no changes"))
    }

    fn patch(repo: &Repo, change: &Change, staged: bool, pick: Pick) -> Patch {
        let (old, new) = repo.both(change, staged);
        let mut lines = Vec::new();
        diff::lines(old.text(), new.text(), 0, &mut lines);
        let chosen = pick(&lines);
        Patch { change: change.clone(), staged, base: None, lines, chosen }
    }

    fn whole(lines: &[DiffLine]) -> Range<usize> {
        next_hunk(lines, 0).unwrap()
    }

    fn only(text: &'static str) -> impl Fn(&[DiffLine]) -> Range<usize> {
        move |lines| {
            let at = lines.iter().position(|l| l.text == text && l.kind.is_change()).unwrap_or_else(|| panic!("no line {text}"));
            at..at + 1
        }
    }

    fn stage(f: &mut Fixture, path: &str, staged: bool, pick: Pick) -> Result<()> {
        let change = change(f, path);
        let patch = patch(&f.repo, &change, staged, pick);
        let op = IndexOp::Edit(f.repo.index_edit(&patch)?);
        f.repo.hold(&op);
        let now = f.repo.recheck(&change);
        f.repo.run(&op)?;
        f.repo.settle(f.repo.index());
        let found = f.repo.status(|_| ())?.into_iter().find(|c| c.path == path).unwrap_or_default();
        assert_eq!((now.staged, now.unstaged), (found.staged, found.unstaged), "{path}");
        Ok(())
    }

    fn discard(f: &mut Fixture, path: &str, staged: bool, pick: Pick) -> Result<()> {
        let change = change(f, path);
        let patch = patch(&f.repo, &change, staged, pick);
        f.repo.discard_lines(&patch)?;
        let now = f.repo.recheck(&change);
        let found = f.repo.status(|_| ())?.into_iter().find(|c| c.path == path).unwrap_or_default();
        assert_eq!((now.staged, now.unstaged), (found.staged, found.unstaged), "{path}");
        Ok(())
    }

    fn send(f: &mut Fixture, op: IndexOp) {
        f.repo.hold(&op);
        f.repo.run(&op).unwrap();
        f.repo.settle(f.repo.index());
    }

    fn stage_file(f: &mut Fixture, path: &str) {
        let change = change(f, path);
        if change.staged.is_some() {
            f.repo.remember(&change);
            f.repo.set_whole(path, true);
        }
        send(f, IndexOp::Stage(vec![path.into()]));
    }

    fn unstage_edits(f: &mut Fixture, path: &str) {
        let edit = f.repo.rewind(path).unwrap();
        send(f, IndexOp::Edit(edit));
    }

    #[test]
    fn new_edits_of_an_added_file_go_in_and_out_alone() {
        let mut f = Fixture::new("stage-edits");
        f.commit(&[("other.txt", "x\n")]);
        f.write("a.txt", TEN);
        stage_file(&mut f, "a.txt");
        assert!(f.repo.rewind("a.txt").is_none());
        for new in [TEN.replace("5\n", "five\n"), TEN.replace("5\n", "five\n").replace("9\n", "")] {
            let before = f.staged_text("a.txt");
            f.write("a.txt", &new);
            for _ in 0..3 {
                stage_file(&mut f, "a.txt");
                assert_eq!(f.staged_text("a.txt"), new);
                unstage_edits(&mut f, "a.txt");
                assert_eq!(f.staged_text("a.txt"), before);
                let now = change(&mut f, "a.txt");
                assert_eq!((now.staged, now.unstaged), (Some(Kind::Added), Some(Kind::Modified)));
            }
            stage_file(&mut f, "a.txt");
        }
    }

    #[test]
    fn a_remembered_version_is_dropped_when_the_index_moves_on() {
        let mut f = Fixture::new("stage-edits-stale");
        f.commit(&[("other.txt", "x\n")]);
        let ready = |f: &mut Fixture| {
            f.write("a.txt", TEN);
            stage_file(f, "a.txt");
            f.write("a.txt", "new\n");
            stage_file(f, "a.txt");
            let changes = f.repo.status(|_| ()).unwrap();
            f.repo.forget_stale(&changes);
            assert!(f.repo.rewind("a.txt").is_some());
        };
        ready(&mut f);
        f.write("a.txt", "outside\n");
        f.git(&["add", "a.txt"]);
        let changes = f.repo.status(|_| ()).unwrap();
        f.repo.forget_stale(&changes);
        assert!(f.repo.rewind("a.txt").is_none());
        ready(&mut f);
        f.git(&["commit", "--quiet", "-m", "x"]);
        let changes = f.repo.status(|_| ()).unwrap();
        f.repo.forget_stale(&changes);
        assert!(f.repo.rewind("a.txt").is_none());
    }

    #[test]
    fn a_hunk_goes_back_to_the_version_staged_before() {
        let mut f = Fixture::new("stage-edits-hunk");
        f.commit(&[("other.txt", "x\n")]);
        f.write("a.txt", TEN);
        stage_file(&mut f, "a.txt");
        let new = TEN.replace("2\n", "two\n").replace("8\n", "");
        f.write("a.txt", &new);
        stage_file(&mut f, "a.txt");
        let change = change(&mut f, "a.txt");
        let (base, data) = f.repo.base_data("a.txt").unwrap();
        let mut lines = Vec::new();
        diff::lines(&data, new.as_bytes(), 0, &mut lines);
        let recent = diff::Recent { base, colors: None, lines: lines.clone() };
        assert_eq!((recent.block_on(1), recent.block_on(3)), (None, None));
        for (line, left) in [(2, TEN.replace("8\n", "")), (7, TEN.replace("2\n", "two\n"))] {
            let patch = Patch { change: change.clone(), staged: true, base: Some(base), lines: lines.clone(), chosen: recent.block_on(line).unwrap() };
            let edit = f.repo.index_edit(&patch).unwrap();
            assert_eq!(edit.data(), left.as_bytes());
        }
        let patch = Patch { change: change.clone(), staged: true, base: Some(base), lines: lines.clone(), chosen: recent.block_on(2).unwrap() };
        f.repo.discard_lines(&patch).unwrap();
        assert_eq!((read(&f, "a.txt"), f.staged_text("a.txt")), (TEN.replace("8\n", ""), TEN.replace("8\n", "")));
    }

    fn read(f: &Fixture, path: &str) -> String {
        std::fs::read_to_string(f.dir.join(path)).unwrap()
    }

    fn refused(result: Result<()>, why: &str) {
        let problem = result.unwrap_err().to_string();
        assert!(problem.contains(why), "{problem}");
    }

    fn entry_line(f: &Fixture, path: &str) -> String {
        output(f, &["ls-files", "-s", "--", path])
    }

    const TEN: &str = "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n";

    #[test]
    fn stages_and_unstages_single_lines() {
        let mut f = Fixture::new("lines");
        f.commit(&[("a.txt", TEN)]);
        f.write("a.txt", &TEN.replace("5\n", "five\nfive and a half\n"));
        stage(&mut f, "a.txt", false, &only("five and a half")).unwrap();
        assert_eq!(f.staged_text("a.txt"), TEN.replace("5\n", "5\nfive and a half\n"));
        stage(&mut f, "a.txt", false, &only("5")).unwrap();
        assert_eq!(f.staged_text("a.txt"), TEN.replace("5\n", "five and a half\n"));
        stage(&mut f, "a.txt", true, &only("five and a half")).unwrap();
        assert_eq!(f.staged_text("a.txt"), TEN.replace("5\n", ""));
        stage(&mut f, "a.txt", true, &whole).unwrap();
        assert_eq!(f.staged_text("a.txt"), TEN);
        assert_eq!(read(&f, "a.txt"), TEN.replace("5\n", "five\nfive and a half\n"));
    }

    #[test]
    fn hunks_queued_before_the_first_one_finishes_all_land() {
        let mut f = Fixture::new("queued");
        let text: String = (0..60).map(|n| format!("{n}\n")).collect();
        let edited = text.replace("\n10\n", "\nten\n10\n").replace("\n30\n", "\n").replace("\n50\n", "\nfifty\n");
        f.commit(&[("a.txt", &text)]);
        f.write("a.txt", &edited);
        let mut now = change(&mut f, "a.txt");
        let mut ops = Vec::new();
        for staged in [false, false, false, true, false] {
            let edit = f.repo.index_edit(&patch(&f.repo, &now, staged, &whole)).unwrap();
            ops.push(IndexOp::Edit(edit));
            f.repo.hold(ops.last().unwrap());
            now = f.repo.recheck(&now);
        }
        assert_eq!((now.staged, now.unstaged), (Some(Kind::Modified), None));
        let mut behind = Repo::with(gix::open(&f.dir).unwrap());
        for op in &ops {
            behind.run(op).unwrap();
        }
        let index = behind.index();
        f.repo.settle(index);
        assert_eq!(f.staged_text("a.txt"), edited);
        assert_eq!(output(&f, &["status", "--porcelain"]), "M  a.txt\n");
    }

    #[test]
    fn a_whole_file_and_a_hunk_in_quick_succession() {
        let mut f = Fixture::new("mixed");
        f.commit(&[("a.txt", TEN)]);
        f.write("a.txt", &TEN.replace("1\n2\n", "one\n2\n").replace("10\n", "ten\n"));
        let now = change(&mut f, "a.txt");
        let all = IndexOp::Stage(vec!["a.txt".into()]);
        f.repo.hold(&all);
        let edit = f.repo.index_edit(&patch(&f.repo, &now, true, &whole)).unwrap();
        f.repo.run(&all).unwrap();
        f.repo.run(&IndexOp::Edit(edit)).unwrap();
        f.repo.settle(f.repo.index());
        assert_eq!(f.staged_text("a.txt"), TEN.replace("10\n", "ten\n"));
    }

    #[test]
    fn nothing_happens_when_the_file_or_the_index_moved_on() {
        let mut f = Fixture::new("moved");
        f.commit(&[("a.txt", TEN)]);
        f.write("a.txt", &TEN.replace("5\n", "five\n"));
        let now = change(&mut f, "a.txt");
        let seen = patch(&f.repo, &now, false, &whole);
        f.write("a.txt", &TEN.replace("5\n", "FIVE\n"));
        refused(f.repo.index_edit(&seen).map(|_| ()), "changed in the meantime");
        refused(f.repo.discard_lines(&seen), "changed in the meantime");
        assert_eq!(read(&f, "a.txt"), TEN.replace("5\n", "FIVE\n"));
        f.write("a.txt", &TEN.replace("5\n", "five\n"));
        let edit = f.repo.index_edit(&seen).unwrap();
        f.write("a.txt", &TEN.replace("1\n2\n", "2\n"));
        f.git(&["add", "a.txt"]);
        refused(f.repo.run(&IndexOp::Edit(edit)), "staged somewhere else");
        assert_eq!(output(&f, &["show", ":a.txt"]), TEN.replace("1\n2\n", "2\n"));
        std::fs::write(f.repo.repo.index_path().with_extension("lock"), "").unwrap();
        refused(f.repo.unstage(&["a.txt"]), "another git command");
    }

    #[test]
    fn lines_without_a_newline_never_merge() {
        let mut f = Fixture::new("newline");
        f.commit(&[("a.txt", "a\nb"), ("b.txt", "a\r\nb"), ("c.txt", "a\nb\n")]);
        f.write("a.txt", "a\nb\nc");
        f.write("b.txt", "a\r\nb\r\nc\r\n");
        f.write("c.txt", "a\nb");
        stage(&mut f, "a.txt", false, &only("c")).unwrap();
        assert_eq!(f.staged_text("a.txt"), "a\nb\nc");
        stage(&mut f, "b.txt", false, &only("c")).unwrap();
        assert_eq!(f.staged_text("b.txt"), "a\r\nb\r\nc\r\n");
        stage(&mut f, "c.txt", false, &whole).unwrap();
        assert_eq!(f.staged_text("c.txt"), "a\nb");
        stage(&mut f, "c.txt", true, &whole).unwrap();
        discard(&mut f, "c.txt", false, &whole).unwrap();
        assert_eq!(read(&f, "c.txt"), "a\nb\n");
    }

    #[test]
    fn line_endings_stay_as_they_are_on_disk() {
        for (setting, attributes) in [("true", ""), ("false", "*.txt text eol=crlf\n"), ("false", "*.txt text=auto eol=crlf\n")] {
            let mut f = Fixture::new(&format!("crlf-{setting}-{}", attributes.len()));
            f.git(&["config", "core.autocrlf", setting]);
            reopen(&mut f);
            let crlf = TEN.replace('\n', "\r\n");
            f.commit(&[(".gitattributes", attributes), ("a.txt", &crlf)]);
            let edited = crlf.replace("1\r\n2", "one\r\n2").replace("10\r\n", "ten\r\n");
            f.write("a.txt", &edited);
            let now = change(&mut f, "a.txt");
            let lines = patch(&f.repo, &now, false, &whole).lines;
            assert_eq!(lines.iter().filter(|l| l.kind.is_change()).count(), 4);
            stage(&mut f, "a.txt", false, &whole).unwrap();
            assert_eq!(f.staged_text("a.txt"), TEN.replace("1\n2", "one\n2"));
            discard(&mut f, "a.txt", false, &whole).unwrap();
            assert_eq!(read(&f, "a.txt"), crlf.replace("1\r\n2", "one\r\n2"));
            discard(&mut f, "a.txt", true, &whole).unwrap();
            assert_eq!(read(&f, "a.txt"), crlf);
            assert_eq!(output(&f, &["status", "--porcelain"]), "");
        }
    }

    #[test]
    fn mixed_line_endings_are_not_rewritten_by_a_discard() {
        let mut f = Fixture::new("mixed-endings");
        f.commit(&[(".gitattributes", "*.txt text\n"), ("a.txt", TEN)]);
        let mixed = TEN.replace("2\n", "two\n").replace("9\n", "9\r\n");
        f.write("a.txt", &mixed);
        refused(discard(&mut f, "a.txt", false, &whole), "git converts");
        assert_eq!(read(&f, "a.txt"), mixed);
        stage(&mut f, "a.txt", false, &whole).unwrap();
        assert_eq!(f.staged_text("a.txt"), TEN.replace("2\n", "two\n"));
    }

    #[test]
    fn filter_programs_only_let_through_what_they_leave_alone() {
        let mut f = Fixture::new("filter");
        f.git(&["config", "filter.mask.clean", "sed s/secret/hidden/"]);
        f.git(&["config", "filter.mask.smudge", "cat"]);
        reopen(&mut f);
        f.commit(&[(".gitattributes", "*.txt filter=mask\n"), ("a.txt", TEN)]);
        f.write("a.txt", &TEN.replace("5\n", "five\n"));
        stage(&mut f, "a.txt", false, &whole).unwrap();
        assert_eq!(f.staged_text("a.txt"), TEN.replace("5\n", "five\n"));
        f.write("a.txt", &TEN.replace("5\n", "five\nsecret\n"));
        refused(stage(&mut f, "a.txt", false, &whole), "git converts");
        refused(discard(&mut f, "a.txt", false, &whole), "git converts");
        assert_eq!(read(&f, "a.txt"), TEN.replace("5\n", "five\nsecret\n"));
        assert_eq!(f.staged_text("a.txt"), TEN.replace("5\n", "five\n"));
    }

    #[test]
    fn new_files() {
        let mut f = Fixture::new("new-files");
        f.write("sub/a.txt", "one\ntwo\nthree\n");
        f.write("run.sh", "echo\n");
        std::fs::set_permissions(f.dir.join("run.sh"), std::fs::Permissions::from_mode(0o755)).unwrap();
        stage(&mut f, "sub/a.txt", false, &only("two")).unwrap();
        assert_eq!(f.staged_text("sub/a.txt"), "two\n");
        assert_eq!(output(&f, &["status", "--porcelain", "sub"]), "AM sub/a.txt\n");
        stage(&mut f, "sub/a.txt", true, &whole).unwrap();
        assert_eq!(entry_line(&f, "sub/a.txt"), "");
        stage(&mut f, "run.sh", false, &whole).unwrap();
        assert!(entry_line(&f, "run.sh").starts_with("100755 "));
        discard(&mut f, "sub/a.txt", false, &only("two")).unwrap();
        assert_eq!(read(&f, "sub/a.txt"), "one\nthree\n");
        discard(&mut f, "sub/a.txt", false, &whole).unwrap();
        discard(&mut f, "run.sh", true, &whole).unwrap();
        assert_eq!(output(&f, &["status", "--porcelain"]), "");
        assert!(!f.dir.join("sub/a.txt").exists() && !f.dir.join("run.sh").exists());
        f.write("sub/b.txt", "one\ntwo\n");
        f.git(&["add", "--intent-to-add", "sub/b.txt"]);
        stage(&mut f, "sub/b.txt", false, &only("one")).unwrap();
        assert_eq!(output(&f, &["status", "--porcelain"]), "AM sub/b.txt\n");
        assert_eq!(f.staged_text("sub/b.txt"), "one\n");
    }

    #[test]
    fn intent_to_add_survives_a_discard() {
        let mut f = Fixture::new("intent");
        f.commit(&[("x", "x\n")]);
        f.write("a.txt", "one\ntwo\n");
        f.git(&["add", "--intent-to-add", "a.txt"]);
        discard(&mut f, "a.txt", false, &only("one")).unwrap();
        assert_eq!(read(&f, "a.txt"), "two\n");
        assert_eq!(output(&f, &["status", "--porcelain"]), " A a.txt\n");
    }

    #[test]
    fn deleted_files() {
        let mut f = Fixture::new("deleted");
        f.commit(&[("sub/a.txt", TEN), ("b", "b\n")]);
        std::fs::remove_dir_all(f.dir.join("sub")).unwrap();
        stage(&mut f, "sub/a.txt", false, &only("3")).unwrap();
        assert_eq!(f.staged_text("sub/a.txt"), TEN.replace("3\n", ""));
        discard(&mut f, "sub/a.txt", false, &only("5")).unwrap();
        assert_eq!(read(&f, "sub/a.txt"), "5\n");
        std::fs::remove_dir_all(f.dir.join("sub")).unwrap();
        stage(&mut f, "sub/a.txt", false, &whole).unwrap();
        assert_eq!(output(&f, &["status", "--porcelain"]), "D  sub/a.txt\n");
        stage(&mut f, "sub/a.txt", true, &only("4")).unwrap();
        assert_eq!(f.staged_text("sub/a.txt"), "4\n");
        stage(&mut f, "sub/a.txt", false, &whole).unwrap();
        discard(&mut f, "sub/a.txt", true, &whole).unwrap();
        assert_eq!(output(&f, &["status", "--porcelain"]), "");
    }

    #[test]
    fn renames_and_modes_are_left_alone() {
        let mut f = Fixture::new("renames");
        f.commit(&[("a.txt", TEN), ("m.txt", TEN)]);
        f.git(&["mv", "a.txt", "b.txt"]);
        f.write("b.txt", &TEN.replace("5\n", "five\n"));
        f.git(&["add", "b.txt"]);
        stage(&mut f, "b.txt", true, &whole).unwrap();
        assert_eq!(output(&f, &["status", "--porcelain"]), "RM a.txt -> b.txt\n");
        stage(&mut f, "b.txt", false, &whole).unwrap();
        discard(&mut f, "b.txt", true, &whole).unwrap();
        assert_eq!(output(&f, &["status", "--porcelain"]), "R  a.txt -> b.txt\n");
        f.write("m.txt", &TEN.replace("5\n", "five\n"));
        std::fs::set_permissions(f.dir.join("m.txt"), std::fs::Permissions::from_mode(0o755)).unwrap();
        stage(&mut f, "m.txt", false, &whole).unwrap();
        assert!(entry_line(&f, "m.txt").starts_with("100644 "));
        assert_eq!(output(&f, &["status", "--porcelain", "m.txt"]), "MM m.txt\n");
        discard(&mut f, "m.txt", true, &whole).unwrap();
        assert_eq!(f.dir.join("m.txt").metadata().unwrap().permissions().mode() & 0o777, 0o755);
    }

    #[test]
    fn links_go_as_a_whole() {
        use std::os::unix::fs::symlink;
        let mut f = Fixture::new("links");
        f.write("target", "x\n");
        symlink("target", f.dir.join("link")).unwrap();
        f.commit(&[("file", "text\n")]);
        std::fs::remove_file(f.dir.join("link")).unwrap();
        symlink("elsewhere", f.dir.join("link")).unwrap();
        refused(stage(&mut f, "link", false, &only("elsewhere")), "only goes as a whole");
        stage(&mut f, "link", false, &whole).unwrap();
        assert!(entry_line(&f, "link").starts_with("120000 "));
        assert_eq!(f.staged_text("link"), "elsewhere");
        discard(&mut f, "link", true, &whole).unwrap();
        assert_eq!(std::fs::read_link(f.dir.join("link")).unwrap(), Path::new("target"));
        std::fs::remove_file(f.dir.join("file")).unwrap();
        symlink("target", f.dir.join("file")).unwrap();
        refused(stage(&mut f, "file", false, &whole), "changed its type");
    }

    #[test]
    fn never_writes_through_a_linked_folder() {
        let mut f = Fixture::new("linked-folder");
        f.commit(&[("sub/a.txt", TEN)]);
        let outside = f.dir.join("outside");
        std::fs::rename(f.dir.join("sub"), &outside).unwrap();
        std::fs::remove_file(outside.join("a.txt")).unwrap();
        std::os::unix::fs::symlink(&outside, f.dir.join("sub")).unwrap();
        refused(discard(&mut f, "sub/a.txt", false, &whole), "behind a link");
        assert!(!outside.join("a.txt").exists());
    }

    #[test]
    fn conflicts_are_refused() {
        let mut f = Fixture::new("conflicts");
        f.commit(&[("a.txt", TEN)]);
        f.git(&["checkout", "--quiet", "-b", "other"]);
        f.commit(&[("a.txt", &TEN.replace("5\n", "other\n"))]);
        f.git(&["checkout", "--quiet", "-"]);
        f.commit(&[("a.txt", &TEN.replace("5\n", "mine\n"))]);
        let _ = run(&f, &["merge", "other"], None, b"");
        let before = (entry_line(&f, "a.txt"), read(&f, "a.txt"));
        refused(stage(&mut f, "a.txt", false, &whole), "has conflicts");
        refused(discard(&mut f, "a.txt", false, &whole), "has conflicts");
        assert_eq!((entry_line(&f, "a.txt"), read(&f, "a.txt")), before);
    }

    #[test]
    fn a_file_that_became_a_folder_leaves_the_index() {
        let mut f = Fixture::new("folder");
        f.commit(&[("a", TEN), ("b/c", TEN)]);
        std::fs::remove_file(f.dir.join("a")).unwrap();
        f.write("a/new.txt", "one\n");
        std::fs::remove_dir_all(f.dir.join("b")).unwrap();
        f.write("b", "one\n");
        stage(&mut f, "a/new.txt", false, &whole).unwrap();
        stage(&mut f, "b", false, &whole).unwrap();
        assert_eq!(output(&f, &["ls-files"]), "a/new.txt\nb\n");
    }

    #[test]
    fn discarding_a_staged_hunk_keeps_newer_edits() {
        let mut f = Fixture::new("newer");
        f.commit(&[("a.txt", TEN)]);
        f.write("a.txt", &TEN.replace("5\n", "five\n"));
        f.git(&["add", "a.txt"]);
        f.write("a.txt", &format!("0\n{}", TEN.replace("5\n", "five\n").replace("9\n", "nine\n")));
        discard(&mut f, "a.txt", true, &whole).unwrap();
        assert_eq!(read(&f, "a.txt"), format!("0\n{}", TEN.replace("9\n", "nine\n")));
        assert_eq!(f.staged_text("a.txt"), TEN);
        f.write("a.txt", &TEN.replace("5\n", "five\n"));
        f.git(&["add", "a.txt"]);
        let newer = TEN.replace("5\n", "FIVE\n");
        f.write("a.txt", &newer);
        refused(discard(&mut f, "a.txt", true, &whole), "newer unstaged edits");
        assert_eq!((read(&f, "a.txt"), f.staged_text("a.txt")), (newer, TEN.replace("5\n", "five\n")));
    }

    #[test]
    fn a_discard_removes_the_picked_one_of_two_identical_lines() {
        let mut f = Fixture::new("identical");
        f.commit(&[("a.txt", "1\n2\n")]);
        f.write("a.txt", "1\na\na\n2\n");
        f.git(&["add", "a.txt"]);
        f.write("a.txt", "one\na\na\n2\n");
        refused(discard(&mut f, "a.txt", true, &only("a")), "newer unstaged edits");
        let second = |lines: &[DiffLine]| only("a")(lines).end..only("a")(lines).end + 1;
        discard(&mut f, "a.txt", true, &second).unwrap();
        assert_eq!((read(&f, "a.txt"), f.staged_text("a.txt")), ("one\na\n2\n".into(), "1\na\n2\n".into()));
    }

    struct Dice(u64);

    impl Dice {
        fn roll(&mut self, sides: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 20) as usize % sides
        }

        fn line(&mut self) -> String {
            let text = ["", "a", "b", "}", "  x", "long line"][self.roll(6)];
            format!("{text}{}", if self.roll(12) == 0 { "\r\n" } else { "\n" })
        }

        fn lines(&mut self) -> Vec<String> {
            (0..self.roll(40)).map(|_| self.line()).collect()
        }

        fn edit(&mut self, mut lines: Vec<String>) -> Vec<String> {
            for _ in 0..self.roll(5) {
                let at = self.roll(lines.len() + 1);
                let end = (at + self.roll(4)).min(lines.len());
                let new: Vec<String> = (0..self.roll(4)).map(|_| self.line()).collect();
                lines.splice(at..end, new);
            }
            if self.roll(4) == 0 && let Some(last) = lines.last_mut() {
                *last = last.trim_end().to_string() + "z";
            }
            lines
        }

        fn text(&mut self, lines: &[String]) -> Option<String> {
            let last = lines.len().saturating_sub(1);
            let whole = |(i, l): (usize, &String)| if i < last && !l.ends_with('\n') { format!("{l}\n") } else { l.clone() };
            (self.roll(8) > 0).then(|| lines.iter().enumerate().map(whole).collect())
        }

        fn pick(&mut self, lines: &[DiffLine]) -> Range<usize> {
            let hunks: Vec<usize> = (0..lines.len()).filter(|&i| lines[i].kind == LineKind::Hunk).collect();
            let hunk = hunk_at(lines, hunks[self.roll(hunks.len())]).unwrap();
            if self.roll(3) == 0 {
                return hunk;
            }
            let (a, b) = (hunk.start + 1 + self.roll(hunk.len() - 1), hunk.start + 1 + self.roll(hunk.len() - 1));
            a.min(b)..a.max(b) + 1
        }
    }

    fn as_git_patch(patch: &Patch, old: &Side, new: &Side) -> Option<Vec<u8>> {
        let sides = [old, new].map(|s| s.text().split_inclusive(|&b| b == b'\n').collect::<Vec<_>>());
        let start = (0..=patch.chosen.start).rev().find(|&i| patch.lines[i].kind == LineKind::Hunk)?;
        let hunk = hunk_at(&patch.lines, start)?;
        let (mut body, mut counts, mut open) = (Vec::new(), [0, 0], [false, false]);
        for i in hunk.clone().skip(1) {
            let line = &patch.lines[i];
            let chosen = patch.chosen.contains(&i);
            let (sign, side) = match line.kind {
                LineKind::Context => (b' ', 1),
                LineKind::Add if chosen => (b'+', 1),
                LineKind::Del if chosen => (b'-', 0),
                LineKind::Add if patch.staged => (b' ', 1),
                LineKind::Del if !patch.staged => (b' ', 0),
                _ => continue,
            };
            let raw = sides[side][[line.old, line.new][side]? as usize - 1];
            for (side, other) in [(0, b'+'), (1, b'-')] {
                if sign != other {
                    if open[side] {
                        return None;
                    }
                    counts[side] += 1;
                    open[side] = !raw.ends_with(b"\n");
                }
            }
            body.push(sign);
            body.extend(raw);
            if !raw.ends_with(b"\n") {
                body.extend(b"\n\\ No newline at end of file\n");
            }
        }
        let path = &patch.change.path;
        let all = patch.lines.iter().enumerate().all(|(i, l)| !l.kind.is_change() || patch.chosen.contains(&i));
        let bits = |side: &Side| format!("{:o}", side.mode.unwrap().bits());
        let (mut from, mut to, mut mode) = (format!("a/{path}"), format!("b/{path}"), String::new());
        if old.mode.is_none() && (all || !patch.staged) {
            (from, mode) = ("/dev/null".into(), format!("new file mode {}\n", bits(new)));
        } else if new.mode.is_none() && (all || patch.staged) {
            (to, mode) = ("/dev/null".into(), format!("deleted file mode {}\n", bits(old)));
        }
        let first = patch.lines[hunk].iter().find_map(|l| if patch.staged { l.new } else { l.old }).unwrap_or(0);
        let mut text = format!("diff --git a/{path} b/{path}\n{mode}--- {from}\n+++ {to}\n@@ -{first},{} +{first},{} @@\n", counts[0], counts[1]).into_bytes();
        text.extend(body);
        Some(text)
    }

    fn tagged(letter: char, side: &Side) -> Vec<u8> {
        let lines = side.text().split_inclusive(|&b| b == b'\n').enumerate();
        lines.flat_map(|(n, line)| [format!("{letter}{n}:").as_bytes(), line].concat()).collect()
    }

    fn untagged(text: &[u8]) -> Vec<u8> {
        text.split_inclusive(|&b| b == b'\n').flat_map(|l| l[l.find_byte(b':').unwrap() + 1..].to_vec()).collect()
    }

    fn scramble(name: &str, dice: &mut Dice, files: usize) -> Fixture {
        let f = Fixture::new(name);
        let base: Vec<Vec<String>> = (0..files).map(|_| dice.lines()).collect();
        let index: Vec<Vec<String>> = base.iter().map(|b| dice.edit(b.clone())).collect();
        let work: Vec<Vec<String>> = index.iter().map(|b| dice.edit(b.clone())).collect();
        for (round, texts) in [base, index, work].into_iter().enumerate() {
            for (i, lines) in texts.iter().enumerate() {
                let path = f.dir.join(format!("{i}"));
                let _ = std::fs::remove_file(&path);
                if let Some(text) = dice.text(lines) {
                    std::fs::write(&path, text).unwrap();
                    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(if dice.roll(6) == 0 { 0o755 } else { 0o644 })).unwrap();
                }
            }
            if round < 2 {
                f.git(&["add", "--all"]);
            }
            if round == 0 {
                f.git(&["commit", "--quiet", "--allow-empty", "-m", "x"]);
            }
        }
        f.git(&["config", "diff.renames", "false"]);
        f
    }

    fn rounds() -> (usize, u64) {
        let var = |name: &str| std::env::var(name).ok().and_then(|v| v.parse::<u64>().ok());
        (var("MG_ROUNDS").unwrap_or(1) as usize, var("MG_SEED").unwrap_or(0x9E37_79B9_7F4A_7C15))
    }

    #[test]
    fn staging_random_lines_matches_git_apply() {
        let (rounds, seed) = rounds();
        for round in 0..rounds {
            let mut dice = Dice(seed.wrapping_add(round as u64 * 0x1234_5679) | 1);
            let mut f = scramble("random-stage", &mut dice, 40);
            reopen(&mut f);
            let (mut compared, mut skipped, mut texts) = (0, Vec::new(), std::collections::HashMap::new());
            let theirs = f.dir.join(".git/theirs");
            std::fs::copy(f.repo.repo.index_path(), &theirs).unwrap();
            for change in f.repo.status(|_| ()).unwrap() {
                let staged = match (change.staged, change.unstaged) {
                    (Some(_), Some(_)) => dice.roll(2) == 0,
                    (staged, _) => staged.is_some(),
                };
                let (old, new) = f.repo.both(&change, staged);
                let mut lines = Vec::new();
                diff::lines(old.text(), new.text(), 0, &mut lines);
                if !lines.iter().any(|l| l.kind == LineKind::Hunk) {
                    continue;
                }
                let chosen = dice.pick(&lines);
                let patch = Patch { change: change.clone(), staged, base: None, lines, chosen };
                let edit = f.repo.index_edit(&patch).unwrap();
                f.repo.run(&IndexOp::Edit(edit)).unwrap();
                let Some(text) = as_git_patch(&patch, &old, &new).filter(|_| patch.lines[patch.chosen.clone()].iter().any(|l| l.kind.is_change())) else {
                    skipped.push(change.path);
                    continue;
                };
                let args: &[&str] = if staged { &["apply", "--cached", "--whitespace=nowarn", "-R"] } else { &["apply", "--cached", "--whitespace=nowarn"] };
                run(&f, args, Some(&theirs), &text).unwrap_or_else(|e| panic!("seed {seed} round {round} {}: {e}\n{}", change.path, String::from_utf8_lossy(&text)));
                texts.insert(change.path, text);
                compared += 1;
            }
            assert!(compared > 10, "only {compared} files compared");
            let list = |index: Option<&Path>| String::from_utf8(run(&f, &["ls-files", "-s"], index, b"").unwrap()).unwrap();
            let entries = |text: String| text.lines().map(|l| l.split_once('\t').unwrap()).filter(|(_, p)| !skipped.iter().any(|s| s == p)).map(|(e, p)| (p.to_string(), e.to_string())).collect::<Vec<_>>();
            let (mine, git) = (entries(list(None)), entries(list(Some(&theirs))));
            for path in texts.keys() {
                let find = |list: &[(String, String)]| list.iter().find(|(p, _)| p == path).cloned();
                assert_eq!(find(&mine), find(&git), "seed {seed} round {round}\n{}", String::from_utf8_lossy(&texts[path]));
            }
            assert_eq!(mine, git);
            let real = output(&f, &["status", "--porcelain=v1", "--no-renames", "--untracked-files=all"]);
            let ours: Vec<Change> = f.repo.status(|_| ()).unwrap();
            for change in &ours {
                let now = f.repo.recheck(change);
                assert_eq!((now.staged, now.unstaged), (change.staged, change.unstaged), "{}\n{real}", change.path);
            }
        }
    }

    #[test]
    fn discarding_random_lines_matches_git() {
        let (rounds, seed) = rounds();
        for round in 0..rounds {
            let mut dice = Dice(seed.wrapping_add(round as u64 * 0x9876_5431) | 1);
            let mut f = scramble("random-discard", &mut dice, 30);
            reopen(&mut f);
            let (mut plain, mut carried, mut refusals) = (0, 0, 0);
            for change in f.repo.status(|_| ()).unwrap() {
                let staged = change.staged.is_some() && (change.unstaged.is_none() || dice.roll(2) == 0);
                let (old, new) = f.repo.both(&change, staged);
                let here = f.repo.worktree_side(&change.path);
                let mut lines = Vec::new();
                diff::lines(old.text(), new.text(), 0, &mut lines);
                if !lines.iter().any(|l| l.kind == LineKind::Hunk) {
                    continue;
                }
                let chosen = dice.pick(&lines);
                let patch = Patch { change: change.clone(), staged, base: None, lines, chosen };
                let (index, file) = (f.dir.join(".git/before"), f.dir.join(&change.path));
                std::fs::copy(f.repo.repo.index_path(), &index).unwrap();
                let result = f.repo.discard_lines(&patch);
                let mine = std::fs::read(&file).ok();
                let context = format!("seed {seed} round {round} {}", change.path);
                if let Err(e) = result {
                    assert!(staged && here != new && e.to_string().contains("newer unstaged edits"), "{context}: {e}");
                    assert_eq!(mine.unwrap_or_default(), here.text(), "{context}");
                    refusals += 1;
                    continue;
                }
                if staged && here.content != new.content {
                    let mut newer = Vec::new();
                    diff::lines(new.text(), here.text(), 0, &mut newer);
                    let index = tagged('i', &new);
                    let work = diff::mix(&index, &tagged('w', &here), &newer, &(0..newer.len()), true).data;
                    let after = diff::mix(&tagged('h', &old), &index, &patch.lines, &patch.chosen, false).data;
                    let paths = ["w", "i", "a"].map(|n| f.dir.join(".git").join(n));
                    for (path, text) in paths.iter().zip([work, index, after]) {
                        std::fs::write(path, text).unwrap();
                    }
                    let paths = paths.each_ref().map(|p| p.to_str().unwrap());
                    let merged = run(&f, &["merge-file", "-p", paths[0], paths[1], paths[2]], None, b"").unwrap_or_else(|e| panic!("{context}: {e}"));
                    assert_eq!(String::from_utf8_lossy(&mine.unwrap_or_default()), String::from_utf8_lossy(&untagged(&merged)), "{context}");
                    carried += 1;
                    continue;
                }
                let reversed = Patch { staged: true, ..patch.clone() };
                let Some(text) = as_git_patch(&reversed, &old, &new).filter(|_| patch.lines[patch.chosen.clone()].iter().any(|l| l.kind.is_change())) else { continue };
                let entry_after = entry_line(&f, &change.path);
                let after = f.dir.join(".git/after");
                std::fs::copy(f.repo.repo.index_path(), &after).unwrap();
                std::fs::copy(&index, f.repo.repo.index_path()).unwrap();
                let _ = std::fs::remove_file(&file);
                if here.mode.is_some() {
                    std::fs::write(&file, here.text()).unwrap();
                    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(if here.mode == Some(Mode::FILE_EXECUTABLE) { 0o755 } else { 0o644 })).unwrap();
                }
                run(&f, &["apply", "-R", "--whitespace=nowarn"], None, &text).unwrap_or_else(|e| panic!("{context}: {e}\n{}", String::from_utf8_lossy(&text)));
                if staged {
                    run(&f, &["apply", "-R", "--cached", "--whitespace=nowarn"], None, &text).unwrap_or_else(|e| panic!("{context}: {e}"));
                }
                assert_eq!(mine.map(|m| String::from_utf8(m).unwrap()), std::fs::read_to_string(&file).ok(), "{context}\n{}", String::from_utf8_lossy(&text));
                assert_eq!(entry_after, entry_line(&f, &change.path), "{context}");
                std::fs::copy(&after, f.repo.repo.index_path()).unwrap();
                plain += 1;
            }
            assert!(plain > 5 && carried + refusals > 0, "{plain} {carried} {refusals}");
        }
    }
}
