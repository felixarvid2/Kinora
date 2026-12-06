//! The play queue: what plays next. Pure bookkeeping, no I/O. The app
//! service loads the entry this returns and advances it when a file ends.

use serde::{Deserialize, Serialize};

/// One thing to play.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueEntry {
    /// Library item, if the entry came from the library.
    pub item_id: Option<i64>,
    pub location: String,
    pub title: String,
    /// Show and episode code, or artist.
    pub subtitle: Option<String>,
    pub kind: Option<String>,
    pub duration_ms: Option<i64>,
    /// The title was given by the caller, so the player shows it.
    #[serde(skip)]
    pub named: bool,
}

impl QueueEntry {
    /// The title the player should show, when the caller gave one.
    pub fn given_title(&self) -> Option<String> {
        self.named.then(|| self.title.clone())
    }

    /// An entry for a file or URL opened directly.
    pub fn for_location(location: &str) -> Self {
        let title = location
            .rsplit(['/', '\\'])
            .find(|s| !s.is_empty())
            .unwrap_or(location)
            .to_string();
        Self {
            item_id: None,
            location: location.to_string(),
            title,
            subtitle: None,
            kind: None,
            duration_ms: None,
            named: false,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RepeatMode {
    #[default]
    Off,
    /// Start over after the last entry.
    All,
    /// Play the current entry again when it ends.
    One,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Queue {
    entries: Vec<QueueEntry>,
    /// Index of the entry that is playing (or was last played).
    current: Option<usize>,
    repeat: RepeatMode,
}

impl Queue {
    pub fn entries(&self) -> &[QueueEntry] {
        &self.entries
    }

    pub fn current_index(&self) -> Option<usize> {
        self.current
    }

    pub fn current(&self) -> Option<&QueueEntry> {
        self.current.and_then(|i| self.entries.get(i))
    }

    pub fn repeat(&self) -> RepeatMode {
        self.repeat
    }

    pub fn set_repeat(&mut self, mode: RepeatMode) {
        self.repeat = mode;
    }

    /// Replace the queue and start at `start` (clamped).
    pub fn replace(&mut self, entries: Vec<QueueEntry>, start: usize) -> Option<&QueueEntry> {
        self.current = (!entries.is_empty()).then(|| start.min(entries.len() - 1));
        self.entries = entries;
        self.current()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.current = None;
    }

    /// What to play when the current entry reached its end on its own.
    pub fn advance_after_end(&mut self) -> Option<&QueueEntry> {
        if self.repeat == RepeatMode::One {
            return self.current();
        }
        self.step_forward()
    }

    /// What to play when the user asks for the next entry. "Repeat one" does
    /// not trap the user on one entry.
    pub fn skip_forward(&mut self) -> Option<&QueueEntry> {
        self.step_forward()
    }

    fn step_forward(&mut self) -> Option<&QueueEntry> {
        let i = self.current?;
        let next = if i + 1 < self.entries.len() {
            i + 1
        } else if self.repeat != RepeatMode::Off && !self.entries.is_empty() {
            0
        } else {
            return None;
        };
        self.current = Some(next);
        self.current()
    }

    pub fn skip_back(&mut self) -> Option<&QueueEntry> {
        let i = self.current?;
        let prev = if i > 0 {
            i - 1
        } else if self.repeat != RepeatMode::Off && !self.entries.is_empty() {
            self.entries.len() - 1
        } else {
            return None;
        };
        self.current = Some(prev);
        self.current()
    }

    pub fn has_next(&self) -> bool {
        self.current
            .is_some_and(|i| i + 1 < self.entries.len() || self.repeat != RepeatMode::Off)
    }

    pub fn has_previous(&self) -> bool {
        self.current
            .is_some_and(|i| i > 0 || self.repeat != RepeatMode::Off)
    }

    pub fn jump(&mut self, index: usize) -> Option<&QueueEntry> {
        if index < self.entries.len() {
            self.current = Some(index);
        }
        self.entries.get(index)
    }

    /// Update an entry's location (e.g. to its canonical path).
    pub fn set_location(&mut self, index: usize, location: &str) {
        if let Some(e) = self.entries.get_mut(index) {
            e.location = location.to_string();
        }
    }

    /// Insert right after the current entry ("Play next").
    pub fn insert_next(&mut self, entries: Vec<QueueEntry>) {
        let at = self.current.map_or(self.entries.len(), |i| i + 1);
        self.entries.splice(at..at, entries);
    }

    /// Add to the end ("Add to queue").
    pub fn append(&mut self, entries: Vec<QueueEntry>) {
        self.entries.extend(entries);
    }

    /// Remove an entry. The entry that is playing cannot be removed.
    pub fn remove(&mut self, index: usize) -> bool {
        if index >= self.entries.len() || Some(index) == self.current {
            return false;
        }
        self.entries.remove(index);
        if let Some(c) = self.current.filter(|c| *c > index) {
            self.current = Some(c - 1);
        }
        true
    }

    /// Move an entry; the current entry stays current wherever it ends up.
    pub fn move_entry(&mut self, from: usize, to: usize) -> bool {
        let len = self.entries.len();
        if from >= len || to >= len {
            return false;
        }
        let entry = self.entries.remove(from);
        self.entries.insert(to, entry);
        if let Some(c) = self.current {
            self.current = Some(if c == from {
                to
            } else if from < c && to >= c {
                c - 1
            } else if from > c && to <= c {
                c + 1
            } else {
                c
            });
        }
        true
    }

    /// Shuffle the entries after the current one (Fisher–Yates with a
    /// small xorshift generator; `seed` makes tests repeatable).
    pub fn shuffle_upcoming(&mut self, seed: u64) {
        let start = self.current.map_or(0, |i| i + 1).min(self.entries.len());
        let upcoming = &mut self.entries[start..];
        let mut x = seed | 1;
        for i in (1..upcoming.len()).rev() {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            upcoming.swap(i, (x % (i as u64 + 1)) as usize);
        }
    }

    /// Point at the entry for `location` if it is in the queue; otherwise
    /// replace the queue with just that location. Keeps the queue in step
    /// when something is opened outside it.
    pub fn sync_to(&mut self, location: &str) {
        if self.current().is_some_and(|e| e.location == location) {
            return;
        }
        match self.entries.iter().position(|e| e.location == location) {
            Some(i) => self.current = Some(i),
            None => {
                self.replace(vec![QueueEntry::for_location(location)], 0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(n: usize) -> Queue {
        let mut q = Queue::default();
        q.replace(
            (0..n)
                .map(|i| QueueEntry::for_location(&format!("/m/{i}.mkv")))
                .collect(),
            0,
        );
        q
    }

    fn at(q: &Queue) -> Option<&str> {
        q.current().map(|e| e.title.as_str())
    }

    #[test]
    fn plays_in_order_and_stops_at_the_end() {
        let mut q = q(3);
        assert_eq!(at(&q), Some("0.mkv"));
        assert_eq!(q.advance_after_end().unwrap().title, "1.mkv");
        assert_eq!(q.advance_after_end().unwrap().title, "2.mkv");
        assert!(q.advance_after_end().is_none());
        assert_eq!(at(&q), Some("2.mkv"), "stays on the last entry");
        assert!(!q.has_next());
        assert_eq!(q.skip_back().unwrap().title, "1.mkv");
    }

    #[test]
    fn repeat_modes() {
        let mut q = q(2);
        q.set_repeat(RepeatMode::One);
        assert_eq!(q.advance_after_end().unwrap().title, "0.mkv");
        assert_eq!(
            q.skip_forward().unwrap().title,
            "1.mkv",
            "next skips even with repeat one"
        );
        q.set_repeat(RepeatMode::All);
        assert_eq!(q.advance_after_end().unwrap().title, "0.mkv");
        assert_eq!(q.skip_back().unwrap().title, "1.mkv");
    }

    #[test]
    fn start_index_is_clamped_and_empty_is_none() {
        let mut q = Queue::default();
        assert!(q.replace(vec![], 3).is_none());
        assert!(q.skip_forward().is_none());
        let mut q2 = self::q(2);
        q2.replace(q2.entries().to_vec(), 9);
        assert_eq!(q2.current_index(), Some(1));
    }

    #[test]
    fn play_next_and_add() {
        let mut q = q(3);
        q.skip_forward();
        q.insert_next(vec![QueueEntry::for_location("/x.mkv")]);
        q.append(vec![QueueEntry::for_location("/y.mkv")]);
        let titles: Vec<_> = q.entries().iter().map(|e| e.title.as_str()).collect();
        assert_eq!(titles, ["0.mkv", "1.mkv", "x.mkv", "2.mkv", "y.mkv"]);
        assert_eq!(q.skip_forward().unwrap().title, "x.mkv");
    }

    #[test]
    fn remove_and_move_keep_the_current_entry() {
        let mut q = q(5);
        q.jump(2);
        assert!(!q.remove(2), "the playing entry stays");
        assert!(q.remove(0));
        assert_eq!(at(&q), Some("2.mkv"));
        assert!(q.move_entry(3, 0)); // 4 to the front
        assert_eq!(at(&q), Some("2.mkv"));
        assert!(q.move_entry(q.current_index().unwrap(), 3));
        assert_eq!(q.current_index(), Some(3));
        assert_eq!(at(&q), Some("2.mkv"));
        assert!(!q.move_entry(0, 10));
    }

    #[test]
    fn shuffle_only_touches_upcoming_entries() {
        let mut q = q(8);
        q.jump(2);
        q.shuffle_upcoming(42);
        let titles: Vec<_> = q.entries().iter().map(|e| e.title.clone()).collect();
        assert_eq!(&titles[..3], ["0.mkv", "1.mkv", "2.mkv"]);
        let mut rest = titles[3..].to_vec();
        assert_ne!(
            rest,
            ["3.mkv", "4.mkv", "5.mkv", "6.mkv", "7.mkv"],
            "order changed"
        );
        rest.sort();
        assert_eq!(
            rest,
            ["3.mkv", "4.mkv", "5.mkv", "6.mkv", "7.mkv"],
            "nothing lost"
        );
    }

    #[test]
    fn sync_follows_files_opened_elsewhere() {
        let mut q = q(3);
        q.sync_to("/m/2.mkv");
        assert_eq!(q.current_index(), Some(2));
        q.sync_to("/other/film.mkv");
        assert_eq!(q.entries().len(), 1);
        assert_eq!(at(&q), Some("film.mkv"));
    }
}
