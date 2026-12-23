//! Subscription that tells an editor about changes from outside, such as host automation.
//!
//! It polls for them with the window and sends a message only when something changed,
//! so an editor rebuilds its view no more often than its controls change.
//! Meters and plots draw on native frames instead and need no message.

use std::hash::Hash;
use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::advanced::subscription::{self, EventStream, Hasher, Recipe};
use iced::futures::{StreamExt as _, future, stream};
use iced_baseview as iced;

use crate::theme_preference::{THEME_POLL_INTERVAL, ThemePreference};

/// Shortest time between two looks for changes, regardless of the display rate.
const CONTROL_INTERVAL: Duration = Duration::from_nanos(16_666_667);

/// What a refresh subscription works with besides the observed state.
pub struct RefreshSource {
    /// Number that tells the instance of the editor from others, such as the address of its parameters.
    pub instance: usize,
    /// Theme that is read from its file from time to time.
    pub theme: Arc<ThemePreference>,
    /// Whether the editor waits for work of its own, and needs a message at every look.
    pub pending_work: bool,
    /// Wakes the polls of the window, absent in tests without one.
    pub notifier: Option<iced::PollSubNotifier>,
}

/// Recipe of the subscription.
struct Refresh<Observe, Message> {
    /// Parts besides the observed state.
    source: RefreshSource,
    /// Reads the observed state.
    observe: Observe,
    /// Message of a change.
    message: Message,
}

impl<Observe, Observation, Message> Recipe for Refresh<Observe, Message>
where
    Observe: Fn() -> Observation + Send + 'static,
    Observation: PartialEq + Send + 'static,
    Message: Clone + Send + 'static,
{
    type Output = Message;

    /// Keeps the subscriptions of independent editors apart, and restarts one whose work mode changes.
    fn hash(&self, state: &mut Hasher) {
        std::any::TypeId::of::<Self>().hash(state);
        self.source.instance.hash(state);
        self.source.pending_work.hash(state);
    }

    /// Looks at most 60 times per second, and sends a message at first and after every change.
    fn stream(self: Box<Self>, input: EventStream) -> stream::BoxStream<'static, Message> {
        let Some(recipe) = subscription::into_recipes(iced::poll_events()).into_iter().next() else {
            return stream::empty().boxed();
        };
        let mut previous = (self.observe)();
        let mut checked = Instant::now();
        let mut theme_read = checked;
        let mut initial = true;
        recipe
            .stream(input)
            .filter_map(move |()| {
                if let Some(notifier) = &self.source.notifier {
                    notifier.notify();
                }
                let now = Instant::now();
                if now.saturating_duration_since(theme_read) >= THEME_POLL_INTERVAL {
                    theme_read = now;
                    self.source.theme.refresh();
                }
                let mut changed = std::mem::take(&mut initial);
                if now.saturating_duration_since(checked) >= CONTROL_INTERVAL {
                    checked = now;
                    let observation = (self.observe)();
                    changed |= self.source.pending_work || observation != previous;
                    previous = observation;
                }
                future::ready(changed.then(|| self.message.clone()))
            })
            .boxed()
    }
}

/// Sends a message whenever the observed state changes.
///
/// The observation runs outside the editor, so it reads atomics and immutable snapshots and never waits.
pub fn subscription<Observation, Message>(
    source: RefreshSource,
    observe: impl Fn() -> Observation + Send + 'static,
    message: Message,
) -> iced::Subscription<Message>
where
    Observation: PartialEq + Send + 'static,
    Message: Clone + Send + 'static,
{
    subscription::from_recipe(Refresh {
        source,
        observe,
        message,
    })
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use iced::futures::executor::block_on;

    use super::*;

    /// Runs a number of window polls, spaced so that each one looks for changes,
    /// and returns how many messages they sent. The observed number follows the given function of the poll.
    fn messages(pending_work: bool, value: fn(u32) -> u32) -> usize {
        let observed = Arc::new(AtomicU32::new(value(0)));
        let read = Arc::clone(&observed);
        let recipe = Box::new(Refresh {
            source: RefreshSource {
                instance: 1,
                theme: Arc::new(ThemePreference::in_memory()),
                pending_work,
                notifier: None,
            },
            observe: move || read.load(Ordering::Relaxed),
            message: (),
        });
        let input = stream::iter(0..4_u32)
            .map(move |poll| {
                std::thread::sleep(CONTROL_INTERVAL + Duration::from_millis(1));
                observed.store(value(poll), Ordering::Relaxed);
                subscription::Event::Interaction {
                    window: iced::window::Id::unique(),
                    event: iced::Event::Window(iced::window::Event::Moved(iced::Point::ORIGIN)),
                    status: iced::event::Status::Ignored,
                }
            })
            .boxed();
        block_on(recipe.stream(input).collect::<Vec<_>>()).len()
    }

    /// Unchanged state sends only the first message, and a change or work of the editor sends one per look.
    #[test]
    fn only_changes_and_pending_work_send_messages() {
        assert_eq!(messages(false, |_| 5), 1);
        assert_eq!(messages(false, |poll| u32::from(poll >= 2)), 2);
        assert_eq!(messages(true, |_| 5), 4);
    }
}
