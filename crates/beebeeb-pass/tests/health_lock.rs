//! A lock or sign-out while a health report runs: the report stops and returns nothing, and the breach cache
//! stays empty. A serde error on item JSON never echoes the input.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Mutex, PoisonError};

use beebeeb_pass::TransportError;
use beebeeb_pass::health;
use beebeeb_pass::http::HttpDriver;
use beebeeb_pass::model::{Field, FieldKind, Item, ItemType};
use uuid::Uuid;

/// A lock counts for the whole process: one test at a time.
static ONE: Mutex<()> = Mutex::new(());

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    let mut f = std::pin::pin!(f);
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

/// Answers the first lookup, and the session locks right after it.
struct LocksAfterFirst(Rc<Cell<usize>>);
impl HttpDriver for LocksAfterFirst {
    async fn request(
        &self,
        _: &str,
        _: &str,
        _: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        self.0.set(self.0.get() + 1);
        health::clear_breach_cache();
        Ok((200, String::new()))
    }
}

/// The session locks while the first lookup runs, and that stops it.
struct StoppedByLock;
impl HttpDriver for StoppedByLock {
    async fn request(
        &self,
        _: &str,
        _: &str,
        _: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        health::end_running_reports();
        Err(TransportError::Network("aborted".into()))
    }
}

struct Answers;
impl HttpDriver for Answers {
    async fn request(
        &self,
        _: &str,
        _: &str,
        _: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        Ok((200, String::new()))
    }
}

fn login(title: &str, pw: &str) -> (Uuid, Uuid, Item) {
    let mut i = Item::new(ItemType::Login, title, 1);
    i.fields.push(Field::new("Password", FieldKind::Hidden, pw));
    (Uuid::new_v4(), Uuid::new_v4(), i)
}

#[test]
fn a_lock_during_the_report_returns_no_result() {
    let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let items: Vec<_> = (0..5)
        .map(|n| login(&format!("t{n}"), &format!("Zx{n}-correct-horse-{n}{n}{n}!")))
        .collect();
    let n = Rc::new(Cell::new(0));
    let d = LocksAfterFirst(n.clone());
    let epoch = health::lock_epoch();
    let r = block_on(health::health_report_for_items_until(&d, &items, 0, epoch));
    assert!(r.is_none(), "a locked session gets no report");
    assert_eq!(n.get(), 1, "no lookup after the lock");
    // Already locked before the start: not even one lookup.
    let n2 = Rc::new(Cell::new(0));
    let r = block_on(health::health_report_for_items_until(
        &LocksAfterFirst(n2.clone()),
        &items,
        0,
        epoch,
    ));
    assert!(r.is_none());
    assert_eq!(n2.get(), 0);
}

#[test]
fn a_lookup_that_a_lock_stopped_starts_no_wait() {
    let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let items = [login("Mail", "k7#Wq!4nYr$Mv6@zRt3&Jc")];
    let stopped =
        health::health_report_for_items_until(&StoppedByLock, &items, 0, health::lock_epoch());
    assert!(block_on(stopped).is_none());
    let run = health::health_report_for_items_until(&Answers, &items, 0, health::lock_epoch());
    let report = block_on(run).unwrap();
    assert!(
        !report.breach_unavailable,
        "the next check looks up breaches again"
    );
}
