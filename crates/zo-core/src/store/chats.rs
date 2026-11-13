//! Saved chats: what the sidebar lists under Recents, and what opens again when one is clicked.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use crate::ai::wire::Turn;

/// One take of the rest of a conversation from a message on (what came after your message, as it was when you asked again).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Version {
    pub entries: Vec<Entry>,
    pub history: Vec<Turn>,
    /// The other forks that were made later inside this take.
    #[serde(default)]
    pub sub: BTreeMap<usize, Branch>,
}

/// The takes of one message: asking again (retry) or editing it makes a new one; the arrows switch between them.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Branch {
    pub versions: Vec<Version>,
    pub current: usize,
}

/// One line of what the person sees in a chat. `kind` is the style it is shown in.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Entry {
    pub kind: String,
    pub text: String,
    /// What came with a message from the web app: only small facts are kept (never the picture or the file itself).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attach: Vec<Attach>,
}

/// A picture or a file that was sent with a message: what is shown in the chat afterwards.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Attach {
    /// `image` or `text`.
    pub kind: String,
    pub name: String,
    /// Bytes of the picture or of the text that was sent.
    #[serde(default)]
    pub size: usize,
    /// A small preview picture as a data address (at most 20 KB); empty for files.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub thumb: String,
}

impl Attach {
    /// What a chat that came from somewhere else (the sync) says about attachments is not trusted: the web page shows it, so only
    /// known kinds, plain names and real small preview pictures are kept.
    pub fn clean_all(list: &mut Vec<Attach>) {
        list.retain(|a| a.kind == "image" || a.kind == "text");
        list.truncate(12);
        for a in list.iter_mut() {
            a.name = crate::attach::clean_name(&a.name, "file");
            a.size = a.size.min(100_000_000);
            a.thumb = if a.kind == "image" { crate::attach::clean_thumb_str(&a.thumb) } else { String::new() };
        }
    }
}

impl Chat {
    /// `Attach::clean_all` for every line of the chat, its earlier takes included.
    pub fn clean_attach(&mut self) {
        fn branch(b: &mut Branch) {
            for v in &mut b.versions {
                v.entries.iter_mut().for_each(|e| Attach::clean_all(&mut e.attach));
                v.sub.values_mut().for_each(branch);
            }
        }
        self.entries.iter_mut().for_each(|e| Attach::clean_all(&mut e.attach));
        self.branches.values_mut().for_each(branch);
    }
}

impl Entry {
    /// What a place that only shows text (the desktop window, the terminal, an export) shows for this line: the text, then one
    /// line for each picture or file that came with it.
    pub fn display_text(&self) -> String {
        let mut s = self.text.clone();
        for a in &self.attach {
            if !s.is_empty() {
                s.push('\n');
            }
            s.push_str(&if a.kind == "image" { format!("[image: {}]", a.name) } else { format!("[file: {}]", a.name) });
        }
        s
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Chat {
    pub id: String,
    pub title: String,
    pub updated: u64,
    pub entries: Vec<Entry>,
    /// What the API providers need to continue the conversation.
    #[serde(default)]
    pub history: Vec<Turn>,
    /// Claude Code mode keeps its own conversation under this id.
    #[serde(default)]
    pub session: Option<String>,
    #[serde(default)]
    pub context: String,
    #[serde(default)]
    pub pinned: bool,
    /// By the number of your message (counting from 0): the takes it has had.
    #[serde(default)]
    pub branches: BTreeMap<usize, Branch>,
    /// When the person gave this chat its title (ms since 1970; 0 = the title was made from the first message). A chat with a
    /// title of the person's own keeps it: saving a chat from a window that still has the old title never takes it back, and the
    /// sync counts the time as a change of the chat (`stamp`), because renaming leaves `updated` alone.
    #[serde(default)]
    pub title_at: u64,
}

impl Chat {
    /// Was the title set by the person (renamed)?
    pub fn title_set(&self) -> bool {
        self.title_at > 0
    }

    /// The time the sync compares: the last message or the last rename, whichever is later.
    pub fn stamp(&self) -> u64 {
        self.updated.max(self.title_at)
    }

    /// Takes over the person's title from `stored` when that is newer than this chat's own.
    fn keep_title_of(&mut self, stored: &Chat) {
        if stored.title_at > self.title_at {
            self.title = stored.title.clone();
            self.title_at = stored.title_at;
        }
    }
}

/// The longest title a person can give a chat.
pub const MAX_TITLE_CHARS: usize = 80;

/// A title as it is stored: trimmed, runs of white space made one space. 1..=80 characters, no control characters.
pub fn clean_title(raw: &str) -> Result<String, String> {
    if raw.chars().any(|c| c.is_control() && !c.is_whitespace()) {
        return Err("A title cannot hold control characters.".into());
    }
    let t = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.is_empty() {
        return Err("Type a name for the chat.".into());
    }
    if t.chars().count() > MAX_TITLE_CHARS {
        return Err(format!("A title can have at most {MAX_TITLE_CHARS} characters."));
    }
    Ok(t)
}

/// Gives a chat a title of the person's own. The chat's `updated` stays as it is (the list does not reorder); `title_at` is set
/// later than anything the chat had, so the sync sends the change. Returns the clean title.
pub fn rename(id: &str, raw: &str) -> Result<String, String> {
    let title = clean_title(raw)?;
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = load();
    let c = all.iter_mut().find(|c| c.id == id).ok_or("that chat is gone")?;
    if c.title_set() && c.title == title {
        return Ok(title);
    }
    c.title = title.clone();
    c.title_at = now_millis().max(c.stamp().saturating_add(1));
    write(&all);
    Ok(title)
}

const KEEP: usize = 100;

/// Chats are read, changed and written as a whole file: one change at a time (the window, the service and the sync all write).
static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn path() -> PathBuf {
    crate::audit::data_dir().join("chats.json")
}

pub fn now_millis() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Newest first.
pub fn load() -> Vec<Chat> {
    let mut v: Vec<Chat> = std::fs::read_to_string(path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    v.sort_by(|a, b| b.updated.cmp(&a.updated));
    v
}

fn write(all: &[Chat]) {
    let p = path();
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = p.with_extension("json.tmp");
    if let Ok(s) = serde_json::to_string(all) {
        if !crate::tenant::fits(&p, s.len()) {
            return; // a restricted tenant's storage is full
        }
        if std::fs::write(&tmp, s).is_ok() {
            let _ = std::fs::rename(&tmp, &p);
        }
    }
}

/// What a chat looked like when it was opened for an answer: `upsert_checked` uses it to tell whether the stored chat changed
/// while the answer was being made (a sync, or another device, added messages).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Base {
    pub updated: u64,
    pub entries: usize,
    pub history: usize,
}

impl Base {
    pub fn of(c: &Chat) -> Base {
        Base { updated: c.updated, entries: c.entries.len(), history: c.history.len() }
    }
}

/// Like `upsert`, for a chat that was opened as `base` and has been answered since. When the stored chat is newer than `base` and
/// only grew, what was added meanwhile is kept and the new messages go after it. When it changed in some other way (an edit,
/// a retry) the answer is saved as a separate copy rather than overwriting the newer chat. Returns the id it was saved under.
pub fn upsert_checked(mut chat: Chat, base: Base) -> String {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = load();
    let stored = all.iter().find(|c| c.id == chat.id).filter(|s| s.updated > base.updated).cloned();
    if let Some(s) = stored {
        let same = |a: &[Entry], b: &[Entry]| a.iter().zip(b).all(|(x, y)| x.kind == y.kind && x.text == y.text);
        let grew = chat.entries.len() >= base.entries
            && s.entries.len() >= base.entries
            && chat.history.len() >= base.history
            && s.history.len() >= base.history
            && same(&chat.entries[..base.entries], &s.entries[..base.entries]);
        if grew {
            let mut m = s.clone();
            m.entries.extend(chat.entries[base.entries..].iter().cloned());
            m.history.extend(chat.history[base.history..].iter().cloned());
            m.session = chat.session.clone().or(m.session);
            m.branches = m.snapshot_branches();
            m.updated = chat.updated.max(s.updated.saturating_add(1));
            m.keep_title_of(&chat);
            chat = m;
        } else {
            chat.id = format!("{}-{}", chat.id, chat.updated);
            chat.title = format!("{} (copy)", chat.title);
            chat.pinned = false;
            let id = chat.id.clone();
            all.insert(0, chat);
            all.truncate(KEEP);
            write(&all);
            return id;
        }
    }
    let id = chat.id.clone();
    chat.pinned = all.iter().find(|c| c.id == chat.id).is_some_and(|c| c.pinned);
    if let Some(old) = all.iter().find(|c| c.id == chat.id) {
        chat.keep_title_of(old);
    }
    all.retain(|c| c.id != chat.id);
    all.insert(0, chat);
    all.truncate(KEEP);
    write(&all);
    id
}

/// Adds the chat, or replaces the one with the same id.
pub fn upsert(mut chat: Chat) {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = load();
    // pinning is only changed by `set_pinned`, so saving a chat never loses it
    chat.pinned = all.iter().find(|c| c.id == chat.id).is_some_and(|c| c.pinned);
    if let Some(old) = all.iter().find(|c| c.id == chat.id) {
        chat.keep_title_of(old);
    }
    all.retain(|c| c.id != chat.id);
    all.insert(0, chat);
    all.truncate(KEEP);
    write(&all);
}

/// Pins or unpins a chat. Pinned chats are listed first and keep their order by the last message.
pub fn set_pinned(id: &str, on: bool) {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = load();
    if let Some(c) = all.iter_mut().find(|c| c.id == id) {
        c.pinned = on;
    }
    write(&all);
}

/// Deletes a chat and remembers that it was deleted, so that the sync removes it on the other side too.
pub fn delete(id: &str) {
    let updated = load().iter().find(|c| c.id == id).map_or(0, |c| c.updated);
    delete_quiet(id);
    crate::sync::tombstone("chats", id, updated);
}

/// Deletes a chat without a tombstone (the sync uses this when the deletion came from the other side).
pub fn delete_quiet(id: &str) {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = load();
    all.retain(|c| c.id != id);
    write(&all);
}

/// Would a chat last changed at `updated` still be kept after saving (the list keeps the newest KEEP chats)?
pub fn fits(updated: u64) -> bool {
    let all = load();
    all.len() < KEEP || all.iter().any(|c| c.updated < updated)
}

/// `import`, but only when no chat with that id is stored that is as new or newer, and the chat still fits: the check and the
/// write are one step. Returns whether it was taken in.
pub fn import_if_newer(mut chat: Chat) -> bool {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = load();
    if all.iter().any(|c| c.id == chat.id && c.stamp() >= chat.stamp()) {
        return false;
    }
    let others = all.iter().filter(|c| c.id != chat.id);
    if others.clone().count() >= KEEP && !others.clone().any(|c| c.updated < chat.updated) {
        return false;
    }
    if let Some(old) = all.iter().find(|c| c.id == chat.id) {
        let pinned = old.pinned;
        if old.updated > chat.updated {
            // only the title is newer over there: the messages here are newer, so they stay. The title time goes one past theirs,
            // so this chat is the newer one in the next round and the other side learns of the messages too.
            let mut m = old.clone();
            m.title = chat.title.clone();
            m.title_at = chat.title_at.saturating_add(1);
            chat = m;
        } else if old.title_at > chat.title_at {
            // the messages are newer over there, the title is newer here: take both, and send the title back
            chat.title = old.title.clone();
            chat.title_at = old.title_at.max(chat.stamp().saturating_add(1));
        }
        chat.pinned = pinned;
    }
    all.retain(|c| c.id != chat.id);
    all.push(chat);
    all.sort_by(|a, b| b.updated.cmp(&a.updated));
    all.truncate(KEEP);
    write(&all);
    true
}

/// Takes in a chat that came from the other side, as it is (its time stays; the local pin stays if the chat is here already).
pub fn import(mut chat: Chat) {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = load();
    if let Some(old) = all.iter().find(|c| c.id == chat.id) {
        chat.pinned = old.pinned;
        chat.keep_title_of(old);
    }
    all.retain(|c| c.id != chat.id);
    all.push(chat);
    all.sort_by(|a, b| b.updated.cmp(&a.updated));
    all.truncate(KEEP);
    write(&all);
}

/// A reply as plain words: the marks of bold, code, headings and links taken out, for showing a short preview.
pub fn plain(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find("](") {
        let Some(j) = rest[i..].find(')') else { break };
        out.push_str(&rest[..i]);
        rest = &rest[i + j + 1..];
    }
    out.push_str(rest);
    out.replace(['*', '`', '#', '['], "").replace("\n", " ").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// One search result.
pub struct Hit {
    pub id: String,
    pub title: String,
    /// A few words around the match.
    pub snippet: String,
    pub updated: u64,
}

/// About 90 characters around the first match of `needle` (already lower case) in `text`.
fn snippet_around(text: &str, needle: &str) -> Option<String> {
    let chars: Vec<char> = text.chars().collect();
    let lower: Vec<char> = text.to_lowercase().chars().collect();
    if lower.len() != chars.len() {
        return text.to_lowercase().contains(needle).then(|| chars.iter().take(90).collect());
    }
    let n: Vec<char> = needle.chars().collect();
    let at = (0..lower.len().saturating_sub(n.len().saturating_sub(1))).find(|&i| lower[i..i + n.len()] == n[..])?;
    let start = at.saturating_sub(30);
    let end = (at + n.len() + 60).min(chars.len());
    let mut s: String = chars[start..end].iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
    if start > 0 {
        s = format!("…{s}");
    }
    if end < chars.len() {
        s.push('…');
    }
    Some(plain(&s))
}

/// Chats whose title or text holds `query`, newest first. An empty query lists them all.
pub fn search(query: &str, all: &[Chat]) -> Vec<Hit> {
    let q = query.trim().to_lowercase();
    let mut hits: Vec<Hit> = all.iter().filter_map(|c| {
        if q.is_empty() {
            let first = c.entries.iter().find(|e| e.kind == "msg-ai").or(c.entries.first());
            return Some(Hit { id: c.id.clone(), title: c.title.clone(), snippet: first.map(|e| plain(&e.text).chars().take(90).collect::<String>()).unwrap_or_default(), updated: c.updated });
        }
        if let Some(s) = snippet_around(&c.title, &q) {
            let _ = s;
            let body = c.entries.iter().find(|e| e.kind == "msg-ai").map(|e| plain(&e.text).chars().take(90).collect::<String>()).unwrap_or_default();
            return Some(Hit { id: c.id.clone(), title: c.title.clone(), snippet: body, updated: c.updated });
        }
        c.entries.iter().filter(|e| e.kind == "msg-user" || e.kind == "msg-ai").find_map(|e| snippet_around(&e.text, &q))
            .map(|snippet| Hit { id: c.id.clone(), title: c.title.clone(), snippet, updated: c.updated })
    }).collect();
    hits.sort_by(|a, b| b.updated.cmp(&a.updated));
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chats_are_saved_replaced_listed_newest_first_and_deleted() {
        let _g = super::super::TEST_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("zo-chats-{}", std::process::id()));
        std::env::set_var("XDG_DATA_HOME", &dir);
        let mk = |id: &str, t: u64| Chat { id: id.into(), title: format!("chat {id}"), updated: t, ..Default::default() };
        upsert(mk("a", 1));
        upsert(mk("b", 2));
        upsert(Chat { title: "renamed".into(), ..mk("a", 3) });
        let all = load();
        assert_eq!(all.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(all[0].title, "renamed");
        let found = search("RENAMED", &load());
        assert_eq!(found.len(), 1);
        set_pinned("b", true);
        upsert(Chat { title: "b again".into(), ..mk("b", 9) });
        assert!(load().iter().find(|c| c.id == "b").unwrap().pinned, "saving a chat keeps it pinned");
        assert_eq!(load()[0].id, "b", "newest first");
        set_pinned("b", false);
        assert!(!load().iter().any(|c| c.pinned));
        delete("a");
        assert_eq!(load().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
        std::env::remove_var("XDG_DATA_HOME");
    }
}

#[cfg(test)]
mod search_tests {
    use super::*;

    fn chat(id: &str, title: &str, updated: u64, lines: &[(&str, &str)]) -> Chat {
        Chat { id: id.into(), title: title.into(), updated, entries: lines.iter().map(|(k, t)| Entry { kind: k.to_string(), text: t.to_string(), ..Default::default() }).collect(), ..Default::default() }
    }

    #[test]
    fn finds_by_title_and_by_text_with_a_snippet_newest_first() {
        let all = vec![
            chat("1", "disk space", 1, &[("msg-user", "how full is my disk"), ("msg-ai", "Your root partition is 89% full, mostly in /var/lib.")]),
            chat("2", "photos", 3, &[("msg-user", "find big pictures"), ("msg-ai", "Found 12 files over 20 MB.")]),
            chat("3", "other", 2, &[("msg-user", "what is the DISK speed"), ("msg-tool", "disk hidden in a tool line")]),
        ];
        let hits = search("disk", &all);
        assert_eq!(hits.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(), ["3", "1"], "newest first, only chats that mention it");
        assert!(hits[0].snippet.to_lowercase().contains("disk"));
        assert!(search("zzz", &all).is_empty());
        assert_eq!(search("", &all).len(), 3, "an empty search lists everything");
    }

    #[test]
    fn previews_drop_the_marks_of_markdown() {
        assert_eq!(plain("# A heading\n\nSome **bold** and `code` plus a [link](https://example.com/a)."), "A heading Some bold and code plus a link.");
    }

    #[test]
    fn snippets_cut_around_the_match_and_survive_unicode() {
        let long = format!("{} needle {}", "a".repeat(100), "b".repeat(100));
        let s = snippet_around(&long, "needle").unwrap();
        assert!(s.starts_with('…') && s.ends_with('…') && s.contains("needle") && s.chars().count() < 110);
        assert!(snippet_around("Größe ändern ÄÖÜ", "ändern").is_some());
        assert_eq!(snippet_around("short", "x"), None);
    }
}

// ---- takes: asking again or editing a message keeps what was there as an earlier take ----------------------------------------

impl Chat {
    /// The entry and turn at which your message number `nth` (counting from 0) starts.
    pub fn tail_start(&self, nth: usize) -> Option<(usize, usize)> {
        let at = self.entries.iter().enumerate().filter(|(_, e)| e.kind == "msg-user").map(|(i, _)| i).nth(nth)?;
        let turn_at = self.history.iter().enumerate().filter(|(_, t)| matches!(t, Turn::User(_) | Turn::UserImages(..) | Turn::UserInline(..))).map(|(i, _)| i).nth(nth).unwrap_or(self.history.len());
        Some((at, turn_at))
    }

    /// Keeps the conversation from message `nth` on as a take of its own, opens a new empty one in its place, and cuts the chat there.
    pub fn fork_at(&mut self, nth: usize) -> Option<String> {
        let (at, turn_at) = self.tail_start(nth)?;
        let text = self.entries[at].text.clone();
        let later: Vec<usize> = self.branches.range(nth + 1..).map(|(k, _)| *k).collect();
        let sub: BTreeMap<usize, Branch> = later.into_iter().filter_map(|k| self.branches.remove(&k).map(|b| (k, b))).collect();
        let tail = Version { entries: self.entries.get(at..).map(<[_]>::to_vec).unwrap_or_default(), history: self.history.get(turn_at..).map(<[_]>::to_vec).unwrap_or_default(), sub };
        let b = self.branches.entry(nth).or_insert_with(|| Branch { versions: vec![Version::default()], current: 0 });
        let cur = b.current.min(b.versions.len() - 1);
        b.versions[cur] = tail;
        b.versions.push(Version::default());
        b.current = b.versions.len() - 1;
        let is_last = self.entries.iter().filter(|e| e.kind == "msg-user").count() == nth + 1;
        self.entries.truncate(at);
        self.history.truncate(turn_at);
        if !is_last {
            // Claude Code's own memory of the conversation cannot go back
            self.session = None;
        }
        Some(text)
    }

    /// The takes as they should be stored: the one on show is updated with what is there now.
    pub fn snapshot_branches(&self) -> BTreeMap<usize, Branch> {
        let mut snap = self.branches.clone();
        let keys: Vec<usize> = snap.keys().copied().collect();
        for k in keys.into_iter().rev() {
            let Some((at, turn_at)) = self.tail_start(k) else { continue };
            let sub: BTreeMap<usize, Branch> = snap.range(k + 1..).map(|(i, b)| (*i, b.clone())).collect();
            let tail = Version { entries: self.entries[at..].to_vec(), history: self.history.get(turn_at..).map(<[_]>::to_vec).unwrap_or_default(), sub };
            if let Some(b) = snap.get_mut(&k) {
                let cur = b.current.min(b.versions.len().saturating_sub(1));
                if cur < b.versions.len() {
                    b.versions[cur] = tail;
                }
            }
        }
        snap
    }

    /// Shows an other take of your message number `nth`: `delta` is -1 for the one before and 1 for the one after.
    pub fn switch_version(&mut self, nth: usize, delta: i32) -> bool {
        let Some((at, turn_at)) = self.tail_start(nth) else { return false };
        let (cur, count) = match self.branches.get(&nth) {
            Some(b) => (b.current, b.versions.len()),
            None => return false,
        };
        let next = cur as i32 + delta;
        if next < 0 || next as usize >= count {
            return false;
        }
        let next = next as usize;
        let later: Vec<usize> = self.branches.range(nth + 1..).map(|(k, _)| *k).collect();
        let sub: BTreeMap<usize, Branch> = later.into_iter().filter_map(|k| self.branches.remove(&k).map(|b| (k, b))).collect();
        let outgoing = Version { entries: self.entries[at..].to_vec(), history: self.history.get(turn_at..).map(<[_]>::to_vec).unwrap_or_default(), sub };
        let b = self.branches.get_mut(&nth).expect("checked above");
        b.versions[cur] = outgoing;
        let incoming = b.versions[next].clone();
        b.current = next;
        self.branches.extend(incoming.sub);
        self.entries.truncate(at);
        self.entries.extend(incoming.entries);
        self.history.truncate(turn_at);
        self.history.extend(incoming.history);
        self.session = None;
        true
    }

    /// For each of your messages that has had more than one take: (message number, shown take, how many takes).
    pub fn take_counts(&self) -> Vec<(usize, usize, usize)> {
        self.branches.iter().filter(|(_, b)| b.versions.len() > 1).map(|(k, b)| (*k, b.current, b.versions.len())).collect()
    }
}

#[cfg(test)]
mod take_tests {
    use super::*;

    fn chat() -> Chat {
        let e = |k: &str, t: &str| Entry { kind: k.into(), text: t.into(), ..Default::default() };
        Chat {
            id: "c".into(),
            entries: vec![e("msg-user", "one"), e("msg-ai", "a1"), e("msg-user", "two"), e("msg-ai", "a2")],
            history: vec![Turn::User("one".into()), Turn::Assistant { text: "a1".into(), calls: vec![] }, Turn::User("two".into()), Turn::Assistant { text: "a2".into(), calls: vec![] }],
            ..Default::default()
        }
    }

    #[test]
    fn editing_keeps_the_old_take_and_switching_brings_it_back() {
        let mut c = chat();
        assert_eq!(c.fork_at(1).as_deref(), Some("two"));
        assert_eq!(c.entries.len(), 2);
        // the new take is answered
        c.entries.push(Entry { kind: "msg-user".into(), text: "two, edited".into(), ..Default::default() });
        c.entries.push(Entry { kind: "msg-ai".into(), text: "a2b".into(), ..Default::default() });
        c.history.push(Turn::User("two, edited".into()));
        c.history.push(Turn::Assistant { text: "a2b".into(), calls: vec![] });
        c.branches = c.snapshot_branches();
        assert_eq!(c.take_counts(), vec![(1, 1, 2)]);
        assert!(c.switch_version(1, -1));
        assert_eq!(c.entries[2].text, "two");
        assert_eq!(c.entries[3].text, "a2");
        assert_eq!(c.history.len(), 4);
        assert!(c.switch_version(1, 1));
        assert_eq!(c.entries[2].text, "two, edited");
        assert!(!c.switch_version(1, 1), "no take after the last");
    }

    fn sandbox(name: &str) -> (std::sync::MutexGuard<'static, ()>, PathBuf) {
        let g = super::super::TEST_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("zo-chats-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::env::set_var("XDG_DATA_HOME", &dir);
        (g, dir)
    }

    #[test]
    fn titles_are_cleaned_and_checked() {
        assert_eq!(clean_title("  my \t chat \n here ").unwrap(), "my chat here");
        assert_eq!(clean_title(&"é".repeat(80)).unwrap().chars().count(), 80);
        assert!(clean_title(&"x".repeat(81)).is_err());
        assert!(clean_title("").is_err());
        assert!(clean_title(" \n\t ").is_err());
        assert!(clean_title("a\u{0}b").is_err());
        assert!(clean_title("a\u{1b}[31mb").is_err());
        // 81 characters that shrink to 80 after the white space is collapsed are fine
        assert!(clean_title(&format!("{}   {}", "a".repeat(40), "b".repeat(39))).is_ok());
    }

    #[test]
    fn renaming_keeps_the_time_and_the_order_and_marks_the_title_as_the_persons() {
        let (_g, dir) = sandbox("rename");
        let mk = |id: &str, t: u64| Chat { id: id.into(), title: format!("auto {id}"), updated: t, ..Default::default() };
        upsert(mk("old", 10));
        upsert(mk("new", 20));
        assert!(!load()[1].title_set());
        assert_eq!(rename("old", "  Taxes   2026 ").unwrap(), "Taxes 2026");
        let all = load();
        assert_eq!(all.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["new", "old"], "the order did not change");
        let old = &all[1];
        assert_eq!((old.title.as_str(), old.updated, old.title_set()), ("Taxes 2026", 10, true));
        assert!(old.stamp() > 20 && old.stamp() > old.updated, "the sync sees a change");
        // errors leave everything as it was
        assert!(rename("nope", "x").is_err());
        assert!(rename("old", "   ").is_err());
        assert!(rename("old", &"x".repeat(81)).is_err());
        assert_eq!(load()[1].title, "Taxes 2026");
        // the same title again is not a change
        let at = load()[1].title_at;
        rename("old", "Taxes 2026").unwrap();
        assert_eq!(load()[1].title_at, at);
        // a second rename is later than the first
        rename("old", "Taxes").unwrap();
        assert!(load()[1].title_at > at);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn saving_a_chat_from_a_stale_window_never_takes_the_persons_title_back() {
        let (_g, dir) = sandbox("stale");
        let mk = |t: u64| Chat { id: "c".into(), title: "auto".into(), updated: t, ..Default::default() };
        upsert(mk(10));
        let stale = mk(10);
        rename("c", "Mine").unwrap();
        upsert(Chat { updated: 30, ..stale.clone() });
        let c = &load()[0];
        assert_eq!((c.title.as_str(), c.updated, c.title_set()), ("Mine", 30, true));
        // an answer that was made with the old title
        let base = Base::of(c);
        upsert_checked(Chat { updated: 40, ..stale.clone() }, base);
        assert_eq!(load()[0].title, "Mine");
        // a chat that grew meanwhile, saved from a window that has the old title
        let base = Base::of(&load()[0]);
        import(Chat { updated: 50, title: "Mine".into(), title_at: load()[0].title_at, entries: vec![Entry { kind: "msg-user".into(), text: "hi".into(), ..Default::default() }], ..stale.clone() });
        upsert_checked(Chat { updated: 60, ..stale }, base);
        assert_eq!(load()[0].title, "Mine");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn old_files_without_the_title_time_still_load() {
        let (_g, dir) = sandbox("oldfile");
        std::fs::create_dir_all(&dir).ok();
        let p = path();
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, r#"[{"id":"a","title":"t","updated":5,"entries":[]}]"#).unwrap();
        let all = load();
        assert_eq!((all.len(), all[0].title_at, all[0].title_set()), (1, 0, false));
        assert_eq!(all[0].stamp(), 5);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_title_change_from_the_other_side_is_taken_in_without_losing_newer_messages() {
        let (_g, dir) = sandbox("import");
        let mine = Chat { id: "c".into(), title: "auto".into(), updated: 100, ..Default::default() };
        upsert(mine.clone());
        // theirs: same messages, renamed later (stamp 150)
        let theirs = Chat { title: "Theirs".into(), title_at: 150, ..mine.clone() };
        assert!(import_if_newer(theirs.clone()));
        assert_eq!(load()[0].title, "Theirs");
        assert!(!import_if_newer(theirs), "the same stamp is not newer");
        // older rename: refused
        assert!(!import_if_newer(Chat { title: "Older".into(), title_at: 120, ..mine.clone() }));
        // I have newer messages (200), they only renamed (stamp 300): the messages stay, the title comes in, and my stamp is above theirs
        upsert(Chat { updated: 200, title: "Theirs".into(), ..mine.clone() });
        let theirs2 = Chat { title: "Newest".into(), title_at: 300, ..mine.clone() };
        assert!(import_if_newer(theirs2));
        let c = &load()[0];
        assert_eq!((c.title.as_str(), c.updated), ("Newest", 200));
        assert!(c.stamp() > 300);
        // they have newer messages (400, no rename), I renamed after their old version: both survive
        rename("c", "Mine again").unwrap();
        let mine_at = load()[0].title_at;
        let later = mine_at + 1000;
        assert!(import_if_newer(Chat { updated: later, title: "auto".into(), ..mine }));
        let c = &load()[0];
        assert_eq!((c.title.as_str(), c.updated), ("Mine again", later));
        assert!(c.title_at >= mine_at && c.stamp() >= later);
        let _ = std::fs::remove_dir_all(dir);
    }
}
