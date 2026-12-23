//! Listens to what UDisks2 says about drives that come and go.

use std::collections::BTreeMap;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use zbus::blocking::{Connection, MessageIterator};
use zbus::zvariant::{OwnedObjectPath, OwnedValue};
use zbus::{MatchRule, Message};

use super::{BLOCK, DRIVE};
use crate::drive::Watch;

#[derive(Default)]
struct State {
    /// Grows with every message.
    count: u64,
    /// The count when somebody last waited.
    heard: u64,
    /// The last count at which an object went away.
    gone: BTreeMap<String, u64>,
    /// The connection is closed. Nobody hears anything any more.
    deaf: bool,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub(super) struct News(Arc<Shared>);

impl News {
    /// Has a thread of its own, because a message that nobody takes would hold up the
    /// answers behind it. The thread ends with the connection.
    pub fn listen(connection: &Connection) -> zbus::Result<Self> {
        let rule = MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .sender(super::SERVICE)?
            .path_namespace("/org/freedesktop/UDisks2")?
            .build();
        Ok(News::of(MessageIterator::for_match_rule(rule, connection, None)?)?)
    }

    fn of(messages: impl Iterator<Item = zbus::Result<Message>> + Send + 'static) -> std::io::Result<Self> {
        let shared = Arc::new(Shared::default());
        let to = Arc::clone(&shared);
        std::thread::Builder::new().name("drive-news".to_owned()).spawn(move || {
            for message in messages {
                let Ok(message) = message else { break };
                let gone = what_went(&message);
                let mut state = to.state();
                state.count = state.count.saturating_add(1);
                let count = state.count;
                state.gone.extend(gone.map(|object| (object, count)));
                to.changed.notify_all();
            }
            to.state().deaf = true;
            to.changed.notify_all();
        })?;
        Ok(News(shared))
    }

    pub fn wait(&self, limit: Duration) {
        // Also returns for something that came since the last time, while nobody was waiting.
        // If the connection is closed, the next reading says so. Don't let the caller spin.
        let nothing_new = |state: &mut State| state.count == state.heard;
        let waited = self.0.changed.wait_timeout_while(self.0.state(), limit, nothing_new);
        let (mut state, _) = waited.unwrap_or_else(PoisonError::into_inner);
        state.heard = state.count;
    }

    pub fn watch(&self, objects: [String; 2]) -> Watcher {
        Watcher { since: self.0.state().count, objects, shared: Arc::clone(&self.0) }
    }
}

/// The object that is no longer a drive or a disk.
fn what_went(message: &Message) -> Option<String> {
    let header = message.header();
    match header.member()?.as_str() {
        "InterfacesRemoved" => {
            let (object, interfaces): (OwnedObjectPath, Vec<String>) = message.body().deserialize().ok()?;
            // Formatting takes away others, such as the partition table.
            interfaces.iter().any(|name| name == BLOCK || name == DRIVE).then(|| object.as_str().to_owned())
        }
        "PropertiesChanged" => {
            type Changed = (String, BTreeMap<String, OwnedValue>, Vec<String>);
            let (interface, values, _): Changed = message.body().deserialize().ok()?;
            let no_medium = values.get("MediaAvailable").is_some_and(|value| bool::try_from(value) == Ok(false));
            (interface == DRIVE && no_medium).then(|| header.path().map(ToString::to_string))?
        }
        _ => None,
    }
}

pub(super) struct Watcher {
    since: u64,
    objects: [String; 2],
    shared: Arc<Shared>,
}

impl Watch for Watcher {
    fn is_gone(&self) -> bool {
        let state = self.shared.state();
        self.objects.iter().any(|object| state.gone.get(object).is_some_and(|at| *at > self.since))
    }

    fn is_deaf(&self) -> bool {
        self.shared.state().deaf
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Problem;
    use std::sync::mpsc::channel;
    use std::time::Instant;

    fn wait_for(what: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        while !what() {
            assert!(Instant::now() < end, "it never came");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn removed(object: &str) -> zbus::Result<Message> {
        let object = zbus::zvariant::ObjectPath::try_from(object).unwrap();
        Message::signal("/org/freedesktop/UDisks2", "org.freedesktop.DBus.ObjectManager", "InterfacesRemoved")?.build(&(object, vec![BLOCK]))
    }

    fn check(watcher: &dyn Watch) -> Result<(), Problem> {
        watcher.still_there()
    }

    /// Without news nobody can tell whether the stick is still the same one, so nothing more is written.
    #[test]
    fn a_closed_connection_stops_the_work() {
        let (service, messages) = channel();
        let news = News::of(messages.into_iter()).unwrap();
        let stick = news.watch(["/drive".to_owned(), "/block".to_owned()]);
        service.send(removed("/other")).unwrap();
        wait_for(|| news.0.state().count == 1);
        assert!(check(&stick).is_ok());
        drop(service);
        wait_for(|| stick.is_deaf());
        assert!(!stick.is_gone() && matches!(check(&stick), Err(Problem::NoService)));
        // Somebody who waits is not kept, and nobody spins.
        let began = Instant::now();
        news.wait(Duration::from_millis(50));
        news.wait(Duration::from_millis(50));
        assert!((Duration::from_millis(50)..Duration::from_secs(10)).contains(&began.elapsed()));
    }

    #[test]
    fn a_broken_message_counts_as_no_news_any_more() {
        let news = News::of([Err(zbus::Error::InvalidReply), removed("/block")].into_iter()).unwrap();
        let stick = news.watch(["/drive".to_owned(), "/block".to_owned()]);
        wait_for(|| stick.is_deaf());
        assert!(matches!(check(&stick), Err(Problem::NoService)));
    }

    #[test]
    fn a_stick_that_was_taken_out_is_gone() {
        let (service, messages) = channel();
        let news = News::of(messages.into_iter()).unwrap();
        let stick = news.watch(["/drive".to_owned(), "/block".to_owned()]);
        service.send(removed("/block")).unwrap();
        wait_for(|| stick.is_gone());
        assert!(matches!(check(&stick), Err(Problem::Removed)));
        assert_eq!(removed("/block").unwrap().body().signature().to_string(), "(oas)", "what UDisks2 sends");
        // The next stick in the same place is another one.
        assert!(check(&news.watch(["/drive".to_owned(), "/block".to_owned()])).is_ok());
    }
}
