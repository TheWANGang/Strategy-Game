//! Where games are kept (town/save.rs): in the browser's storage for this page, or natively in the
//! app's. There is the game being played and the one before it.

use eframe::Storage;

use crate::town::save::Save;

/// A game shorter than this many days does not push out the one before it.
pub const SHORT: u64 = 24;

const GAME: &str = "game";
const BEFORE: &str = "game before";
/// Who writes to the first of those: the window that opened it last.
const HOLDER: &str = "game held by";

/// How the last try to keep the game went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kept {
    Yes,
    /// Another window has opened the game since, and keeps it.
    Elsewhere,
    /// The browser does not let it, or has no room.
    No,
}

impl Kept {
    /// Why the game is not being saved, if so.
    pub fn why_not(self) -> Option<&'static str> {
        match self {
            Self::Yes => None,
            Self::Elsewhere => Some("This game is open in another window, which saves it. What you do here is not saved. Reload this page to go on here."),
            Self::No => Some("This browser does not let the game be saved: it may be a private window, or out of room."),
        }
    }
}

fn says(read: Result<Save, String>) -> String {
    read.map_or_else(|_| "one from another version".into(), |s| s.says())
}

pub struct Saves {
    /// Builds of other branches are served from other folders, but share the browser's storage.
    folder: String,
    me: String,
    /// The game being played is not the one that is stored.
    new: bool,
    /// As last written or read.
    written: String,
    pub kept: Kept,
    /// The game to go on with, in a line.
    pub game: Option<String>,
    /// The game before this one, in a line.
    pub before: Option<String>,
    /// That one can be read. If not it is only kept.
    pub before_opens: bool,
}

impl Saves {
    pub fn new(folder: String, me: String, storage: Option<&dyn Storage>) -> Self {
        let mut s = Self { folder, me, new: true, written: String::new(), kept: Kept::Yes, game: None, before: None, before_opens: false };
        s.look(storage);
        s
    }

    fn key(&self, name: &str) -> String {
        if self.folder.is_empty() { name.into() } else { format!("{name} {}", self.folder) }
    }

    fn get(&self, storage: Option<&dyn Storage>, name: &str) -> Option<String> {
        storage?.get_string(&self.key(name)).filter(|s| !s.is_empty())
    }

    /// Reads what games there are.
    pub fn look(&mut self, storage: Option<&dyn Storage>) {
        self.game = self.stored(storage).map(says);
        let before = self.get(storage, BEFORE).map(|t| Save::read(&t));
        self.before_opens = matches!(before, Some(Ok(_)));
        self.before = before.map(says);
    }

    /// The game that is stored, or why it cannot be read.
    pub fn stored(&self, storage: Option<&dyn Storage>) -> Option<Result<Save, String>> {
        self.get(storage, GAME).map(|t| Save::read(&t))
    }

    /// The stored game is the one being played from here on.
    pub fn take_up(&mut self, storage: &mut dyn Storage) {
        self.written = self.get(Some(storage), GAME).unwrap_or_default();
        self.new = false;
        self.kept = Kept::Yes;
        storage.set_string(&self.key(HOLDER), self.me.clone());
    }

    /// Another game than the stored one is played from here on. That one is put by once there is
    /// something of this to keep.
    pub fn begin(&mut self) {
        self.new = true;
        self.kept = Kept::Yes;
    }

    /// Writes the game being played, if anything has changed.
    pub fn keep(&mut self, storage: &mut dyn Storage, game: &Save) {
        if self.new {
            self.put_by(storage);
            storage.set_string(&self.key(HOLDER), self.me.clone());
            self.new = false;
        }
        if self.get(Some(storage), HOLDER).is_some_and(|by| by != self.me) {
            self.kept = Kept::Elsewhere;
            return;
        }
        let text = game.text();
        if text == self.written && self.kept == Kept::Yes {
            return;
        }
        let key = self.key(GAME);
        storage.set_string(&key, text.clone());
        // It does not say so when there is no room.
        self.kept = if storage.get_string(&key).as_deref() == Some(&text) { Kept::Yes } else { Kept::No };
        self.written = text;
        self.game = Some(game.says());
    }

    /// The stored game becomes the one before, unless it had hardly begun.
    fn put_by(&mut self, storage: &mut dyn Storage) {
        let Some(old) = self.get(Some(storage), GAME) else { return };
        let short = Save::read(&old).is_ok_and(|s| s.day() < SHORT);
        if !short || self.get(Some(storage), BEFORE).is_none() {
            let (key, old_game) = (self.key(BEFORE), self.key(GAME));
            // Never two copies more than there is room for.
            storage.set_string(&old_game, String::new());
            storage.set_string(&key, old);
        }
        self.look(Some(storage));
    }

    /// Changes the stored game and the one before it for each other.
    pub fn swap(&mut self, storage: &mut dyn Storage) {
        let (now, before) = (self.get(Some(storage), GAME), self.get(Some(storage), BEFORE));
        // Neither is stored twice in between, for which there might be no room.
        storage.set_string(&self.key(GAME), String::new());
        storage.set_string(&self.key(BEFORE), now.unwrap_or_default());
        storage.set_string(&self.key(GAME), before.unwrap_or_default());
        self.look(Some(storage));
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::town::save::tests::a_save;

    /// Takes no text longer than `room`, and like a browser says nothing of it.
    struct Browser {
        all: BTreeMap<String, String>,
        room: usize,
    }

    impl Storage for Browser {
        fn get_string(&self, key: &str) -> Option<String> {
            self.all.get(key).cloned()
        }
        fn set_string(&mut self, key: &str, value: String) {
            if value.len() <= self.room {
                self.all.insert(key.into(), value);
            }
        }
        fn remove_string(&mut self, key: &str) {
            self.all.remove(key);
        }
        fn flush(&mut self) {}
    }

    fn browser() -> Browser {
        Browser { all: BTreeMap::new(), room: usize::MAX }
    }

    fn open(b: &Browser, me: &str) -> Saves {
        Saves::new("/main".into(), me.into(), Some(b))
    }

    fn day(s: &Saves, b: &Browser) -> Option<u64> {
        s.stored(Some(b)).map(|r| r.map_or(0, |s| s.day()))
    }

    #[test]
    fn a_new_game_puts_the_last_one_by() {
        let mut b = browser();
        let mut s = open(&b, "a");
        assert!(s.game.is_none() && s.stored(Some(&b)).is_none());
        s.begin();
        s.keep(&mut b, &a_save(90));
        assert!(s.kept == Kept::Yes && s.game.is_some() && s.before.is_none());

        let mut s = open(&b, "b");
        assert_eq!(day(&s, &b), Some(90));
        s.begin();
        assert_eq!(day(&s, &b), Some(90), "nothing is put by before there is something new");
        s.keep(&mut b, &a_save(2));
        assert_eq!(day(&s, &b), Some(2));
        assert!(s.before.as_ref().is_some_and(|s| s.contains("winter") || s.contains("year")));

        // One that has hardly begun gives way to the next, and not the long one before it.
        s.begin();
        s.keep(&mut b, &a_save(3));
        s.swap(&mut b);
        assert_eq!(day(&s, &b), Some(90));
        s.swap(&mut b);
        assert_eq!(day(&s, &b), Some(3));
    }

    #[test]
    fn what_cannot_be_read_is_put_by_as_it_is() {
        let mut b = browser();
        b.set_string("game /main", r#"{"format":99,"build":"later","more":1}"#.into());
        let mut s = open(&b, "a");
        let why = s.stored(Some(&b)).and_then(Result::err).unwrap();
        assert!(why.contains("later"), "{why}");
        s.begin();
        s.keep(&mut b, &a_save(1));
        assert!(b.all["game before /main"].contains("later"));
        assert!(s.before.is_some() && !s.before_opens);
    }

    #[test]
    fn only_the_window_that_opened_it_last_writes() {
        let mut b = browser();
        let mut old = open(&b, "a");
        old.keep(&mut b, &a_save(30));
        let mut new = open(&b, "b");
        new.take_up(&mut b);
        new.keep(&mut b, &a_save(40));
        old.keep(&mut b, &a_save(31));
        assert_eq!((old.kept, new.kept), (Kept::Elsewhere, Kept::Yes));
        assert_eq!(day(&new, &b), Some(40));
    }

    #[test]
    fn it_is_noticed_when_there_is_no_room() {
        let mut b = Browser { room: 100, ..browser() };
        let mut s = open(&b, "a");
        s.keep(&mut b, &a_save(30));
        assert_eq!(s.kept, Kept::No);
        b.room = usize::MAX;
        s.keep(&mut b, &a_save(30));
        assert_eq!(s.kept, Kept::Yes);
    }

    #[test]
    fn builds_of_other_branches_keep_their_own() {
        let mut b = browser();
        open(&b, "a").keep(&mut b, &a_save(30));
        assert!(Saves::new("/other".into(), "a".into(), Some(&b)).stored(Some(&b)).is_none());
    }
}
