//! What is left out for a crate because it costs more than it gives (`docs/rest.md`). Nothing here decides whether a result is right: when a
//! note is missing or damaged, a build does more work than it needs, or less, and the program is the same.

use crate::state::{self, FileId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

/// Builds whose sources are remembered, to notice that somebody went back to one of them.
const SOURCES: usize = 5;
/// After such a chance was missed the notes are kept for that many edits.
const AWAKE: u32 = 10;
/// Measured links that decide.
const LINKS: usize = 3;
/// Links after which linking in place is tried again.
const AGAIN: u32 = 30;

/// Where the last line of git's own log that is about another commit put into the folder begins, and that line: a change of branch, a reset, a merge. A commit
/// is none of them, the files stay as they are. `None`: no git here, or no such log.
fn branch() -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut log = fs::File::open(crate::same::git_folder(None)?.join("logs").join("HEAD")).ok()?;
    let size = log.metadata().ok()?.len();
    log.seek(SeekFrom::Start(size.saturating_sub(16 << 10))).ok()?;
    let mut text = Vec::new();
    log.read_to_end(&mut text).ok()?;
    Some(last_move(&String::from_utf8_lossy(&text)))
}

/// `<commit before> <commit after> <who> <time> <zone>\t<what>`
fn last_move(log: &str) -> String {
    let moves = |l: &&str| {
        let (Some((before, rest)), Some((_, what))) = (l.split_once(' '), l.split_once('\t')) else { return false };
        !rest.starts_with(before) && !what.starts_with("commit")
    };
    log.lines().rev().find(moves).unwrap_or_default().to_owned()
}

/// Of a program: the branch that its last build stood on.
const BRANCH: &str = "branch";
/// After every build of a program, whatever was done for it.
pub fn note_branch(dir: &Path) {
    let file = dir.join(BRANCH);
    let done = branch().and_then(|b| state::write_atomic(&file, b.as_bytes()).ok());
    if done.is_none() { let _ = fs::remove_file(file); }
}
/// Did somebody go to another branch since the last build? He may come back, and an edit alone is seldom taken back to a text in the middle. `None`: nobody knows.
pub fn went_elsewhere(dir: &Path) -> Option<bool> { Some(fs::read_to_string(dir.join(BRANCH)).ok()? != branch()?) }

/// `RAVUST_HANDS_OFF=0`: the notes about a program that has crates of the project below it never rest, and every link goes through this tool. Whoever asks
/// for a certain way to link small programs, too, gets that.
pub fn never_hands_off() -> bool {
    let is = |name: &str, values: &[&str]| std::env::var_os(name).is_some_and(|v| values.iter().any(|w| v == *w));
    is(var!("HANDS_OFF"), &["0"]) || is(var!("INPLACE"), &["now"]) || is(var!("ONCE"), &["1", "full"])
}

/// Notes about the last state of a program, and its earlier states. They rest while somebody edits it: only an edit or a branch that is taken back can use
/// them, and the state before the first edit is still there.
#[derive(Default, Serialize, Deserialize)]
pub struct Notes { inputs: BTreeMap<String, FileId>, sources: Vec<String>, awake: u32, resting: bool }

const NOTES: &str = "rest.json";

fn sum(inputs: &BTreeMap<String, FileId>) -> String { blake3::hash(inputs.iter().map(|(f, i)| format!("{f}\n{}\n", i.hash)).collect::<String>().as_bytes()).to_hex().to_string() }

impl Notes {
    pub fn load(dir: &Path) -> Self { fs::read(dir.join(NOTES)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default() }
    fn save(&self, dir: &Path) { if let Ok(b) = serde_json::to_vec(self) { let _ = state::write_atomic(&dir.join(NOTES), &b); } }
    /// Was the program edited in this folder before?
    pub fn known(dir: &Path) -> bool { dir.join(NOTES).is_file() }

    /// Is nothing kept of this program now? When the source of now was compiled before, a chance was missed, and the notes come back.
    pub fn rest(&mut self, dir: &Path) -> bool {
        if !self.resting { return false; }
        if went_elsewhere(dir) == Some(true) { self.resting = false; self.save(dir); return false; }
        let now: Option<BTreeMap<String, FileId>> = self.inputs.iter().map(|(f, i)| Some((f.clone(), state::identify(Path::new(f), Some(i))?))).collect();
        if let Some(s) = now.map(|n| sum(&n)).filter(|s| self.sources.contains(s)) {
            // The source of the last build: something else changed. A program is worth its notes then, for after the next such change it only has to be linked.
            if self.sources.last() != Some(&s) { self.awake = AWAKE; }
            self.resting = false;
            self.save(dir);
        }
        self.resting
    }

    /// An edit of a program whose state has just been put away. Does it rest from now on? `alone`: no crate of the project stands below it.
    pub fn lie_down(&mut self, dir: &Path, was: &BTreeMap<String, FileId>, alone: bool) -> bool {
        // Git tells it. Without git only somebody who came back once does, and a program that its notes can spare more than that keeps them.
        let rests = match went_elsewhere(dir) { Some(e) => !e, None if alone => { self.awake = self.awake.saturating_sub(1); self.awake == 0 } None => false };
        // First in the list, where it stays: its state is put away.
        if rests { self.resting = true; self.add(was.clone()); self.sources.rotate_right(1); }
        self.save(dir);
        self.resting
    }

    fn add(&mut self, inputs: BTreeMap<String, FileId>) {
        let s = sum(&inputs);
        self.sources.retain(|o| *o != s);
        self.sources.push(s);
        if self.sources.len() > SOURCES { self.sources.remove(1); }
        self.inputs = inputs;
    }

    /// After a build: what it was made from.
    pub fn built(&mut self, dir: &Path, files: Vec<String>) {
        let inputs: Option<BTreeMap<String, FileId>> = files.into_iter().map(|f| { let i = state::identify(Path::new(&f), self.inputs.get(&f))?; Some((f, i)) }).collect();
        if let Some(i) = inputs { self.add(i); self.save(dir); }
    }
}

/// How long the last links of a program took, in milliseconds: from nothing, and in place with all that belongs to it.
#[derive(Default, Serialize, Deserialize)]
pub struct Links { plain: u64, /** The link from nothing before that one. */ #[serde(default)] before: u64, place: Vec<u64>, since: u32, then: u64, /** All that rustc did for the program when it called the linker itself, the shortest one. */ #[serde(default)] whole: u64, /** Is the program made in two parts, or will it be when the packages have their image (`once.rs`)? `None`: nobody knows yet. */ #[serde(default)] pub parts: Option<bool>, /** The last link of the project's part alone, with all that belongs to it. */ #[serde(default)] split: u64, /** For which packages two parts were refused, and for how many links nobody asks again. */ #[serde(default)] refused: (String, u32) }

/// Milliseconds.
const LONG: u64 = 700;
const SHORT: u64 = 1000;
/// The debug information of the project's own code is most of such a link, and it is written anew each time. A large project has so much of it that patching a program in one piece can be quicker.
const LONG_PART: u64 = 2000;
/// To find out that a program cannot be made in two parts takes nearly a second in a large one. The reason can lie in the project as well, so after some links it is looked for again.
const REFUSED: u32 = 20;
const TIMES: &str = "links.json";

impl Links {
    pub fn load(dir: &Path) -> Self { fs::read(dir.join(TIMES)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default() }
    pub fn save(&self, dir: &Path) { if let Ok(b) = serde_json::to_vec(self) { let _ = state::write_atomic(&dir.join(TIMES), &b); } }

    /// Linking in place lost every time.
    pub fn rest(&mut self) -> bool {
        if self.place.len() < LINKS || self.place.iter().any(|p| *p < self.plain) { return false; }
        // It could be worth it by now.
        if self.since >= AGAIN || self.plain >= 2 * self.then.max(1) { self.place.clear(); self.since = 0; return false; }
        true
    }
    pub fn in_place(&mut self, ms: u64) {
        self.place.push(ms);
        if self.place.len() > LINKS { self.place.remove(0); }
        (self.since, self.then) = (0, self.plain);
    }
    /// Were two parts refused for these packages a few links ago? Every question counts as a link.
    pub fn is_refused(&mut self, packages: &str) -> bool {
        if self.refused.0 != packages || self.refused.1 == 0 { return false; }
        self.refused.1 -= 1;
        true
    }
    pub fn refuse(&mut self, packages: String) { self.refused = (packages, REFUSED); }
    pub fn in_parts(&mut self, ms: u64) { self.split = ms; self.parts = Some(true); }
    /// Did the project's part alone take so long that a link in place may win? Once both are known the quicker one is taken.
    pub fn prefers_place(&self) -> bool { self.split >= LONG_PART && self.place.iter().min().is_none_or(|p| *p < self.split) }
    /// Is a link from nothing so long that the packages are worth an image of their own (`once.rs`)? Linking in place takes a small program less than the own part alone. `None`: not known yet.
    pub fn is_long(&self) -> Option<bool> { (self.plain > 0).then_some(self.plain >= LONG) }
    /// Is a link from nothing so short that nothing this tool can do about it is worth its own time? What a full computer made longer once does not count.
    pub fn is_shortest(&self) -> bool { self.plain > 0 && [self.plain, self.before].iter().any(|ms| (1..LONG).contains(ms)) }
    /// rustc has called the linker itself, and nobody saw how long that took. When all of it takes much longer than before, the next link is measured.
    pub fn alone(&mut self, ms: u64) {
        if self.whole > 0 && ms > 2 * self.whole + SHORT { *self = Self::default(); return; }
        self.whole = if self.whole == 0 { ms } else { self.whole.min(ms) };
        self.refused.1 = self.refused.1.saturating_sub(1);
    }
    /// Can this tool do nothing for the program with a linker that cannot patch? Two parts are refused, and it is not yet time to ask again.
    pub fn is_refused_now(&self) -> bool { self.parts == Some(false) && (self.refused.0.is_empty() || self.refused.1 > 0) }
    /// The linker was called as rustc asked for it.
    pub fn handed_on(&mut self, packages: String, is_for_good: bool, ms: u64) {
        self.from_nothing(ms);
        self.parts = Some(false);
        if is_for_good || self.refused.0 != packages { self.refuse(packages); } else { self.refused.1 = self.refused.1.saturating_sub(1); }
    }
    pub fn is_refused_for(&self, packages: &str) -> bool { self.is_refused_now() && self.refused.0 == packages && self.refused.1 > 0 }
    /// Is a link from nothing so short that a link in place that ends in a crash costs more than one that works can give?
    /// The computer can be full during one of them, so the shorter one of the last two tells.
    pub fn is_short(&self) -> bool { [self.plain, self.before].iter().any(|ms| (1..SHORT).contains(ms)) }
    pub fn from_nothing(&mut self, ms: u64) { (self.before, self.plain) = (self.plain, ms); self.since = self.since.saturating_add(1); }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_link_that_loses_three_times_rests_and_is_tried_again() {
        let mut l = Links::default();
        assert!(!l.is_short(), "not known yet");
        l.from_nothing(100);
        assert!(l.is_short());
        for ms in [120, 130] { l.in_place(ms); assert!(!l.rest(), "too early"); }
        l.in_place(110);
        assert!(l.rest());
        for _ in 0..29 { l.from_nothing(100); assert!(l.rest()); }
        l.from_nothing(100);
        assert!(!l.rest(), "tried again after a while");
        for ms in [120, 130, 110] { l.in_place(ms); }
        l.from_nothing(210);
        assert!(!l.rest(), "the program has grown");
        assert!(l.is_shortest());
        for ms in [230, 90, 240] { l.in_place(ms); }
        assert!(!l.rest(), "it won once");
        l.from_nothing(3000);
        assert!(l.is_short(), "once on a full computer");
        assert!(l.is_shortest(), "once on a full computer");
        l.from_nothing(3000);
        assert!(!l.is_short() && !l.is_shortest());
    }

    #[test]
    fn the_quicker_of_two_parts_and_in_place() {
        let mut l = Links::default();
        assert!(!l.prefers_place(), "not known yet");
        l.in_parts(1100);
        assert!(!l.prefers_place(), "a small project");
        l.in_parts(5400);
        assert!(l.prefers_place(), "worth a try");
        l.in_place(2700);
        assert!(l.prefers_place());
        l.in_parts(2500);
        assert!(!l.prefers_place(), "the project's part is quicker by now");
    }

    #[test]
    fn a_refusal_holds_for_the_same_packages_and_some_links() {
        let mut l = Links::default();
        assert!(!l.is_refused("a") && !l.is_refused(""));
        l.refuse("a".into());
        assert!(!l.is_refused("b"), "other packages");
        for n in 0..REFUSED { assert!(l.is_refused("a"), "{n}"); }
        assert!(!l.is_refused("a"), "asked again");
    }

    #[test]
    fn a_program_that_grows_is_measured_again() {
        let mut l = Links::default();
        assert!(!l.is_shortest(), "not known yet");
        l.from_nothing(300);
        for ms in [900, 800, 2500] { l.alone(ms); assert!(l.is_shortest(), "{ms}"); }
        l.alone(2700);
        assert!(!l.is_shortest(), "it has grown");
    }

    #[test]
    fn what_git_says_about_branches() {
        let line = |before: &str, after: &str, what: &str| format!("{before} {after} A B <a@b> 1 +0300\t{what}\n");
        let old = line("a", "b", "checkout: moving from one to two");
        assert_eq!(last_move(""), "");
        assert_eq!(last_move(&old), old.trim_end());
        // A commit, a new branch that begins here, and a stash leave the files as they are.
        for more in [line("b", "c", "commit: x"), line("b", "c", "commit (amend): x"), line("b", "b", "checkout: moving from two to three"), line("b", "b", "reset: moving to HEAD")] { assert_eq!(last_move(&(old.clone() + &more)), old.trim_end(), "{more}"); }
        for more in [line("b", "a", "checkout: moving from two to one"), line("b", "a", "reset: moving to HEAD~1"), line("b", "d", "merge x: Fast-forward")] { assert_eq!(last_move(&(old.clone() + &more)), more.trim_end()); }
    }

    #[test]
    fn who_goes_back_wakes_the_notes() {
        let dir = std::env::temp_dir().join(format!("ravust-rest-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("main.rs");
        let name = file.to_string_lossy().into_owned();
        let write = |t: &str| { fs::write(&file, t).unwrap(); BTreeMap::from([(name.clone(), state::identify(&file, None).unwrap())]) };
        let first = write("first");
        let mut n = Notes::load(&dir);
        assert!(!n.rest(&dir), "nothing rests before the first edit");
        write("second, longer");
        assert!(!n.lie_down(&dir, &first, false), "nobody knows of branches here, and there are crates below");
        assert!(n.lie_down(&dir, &first, true));
        assert!(Notes::load(&dir).rest(&dir));
        n.built(&dir, vec![name.clone()]);
        write("the third text, of another length");
        assert!(Notes::load(&dir).rest(&dir));
        write("first");
        let mut n = Notes::load(&dir);
        assert!(!n.rest(&dir), "the source of the first build is back");
        for i in 1..AWAKE { assert!(!n.lie_down(&dir, &first, true), "edit {i} after it"); }
        assert!(n.lie_down(&dir, &first, true));
        // A file that is gone, and notes nobody can read.
        fs::remove_file(&file).unwrap();
        assert!(Notes::load(&dir).rest(&dir));
        fs::write(dir.join(NOTES), "{").unwrap();
        assert!(!Notes::load(&dir).rest(&dir));
        fs::remove_dir_all(&dir).unwrap();
    }
}
