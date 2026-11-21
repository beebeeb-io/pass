//! `AuthSession::sign_out_remote` against a fake driver.

use std::cell::RefCell;
use std::rc::Rc;

use beebeeb_pass::TransportError;
use beebeeb_pass::auth::AuthSession;
use beebeeb_pass::http::HttpDriver;

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    let mut f = std::pin::pin!(f);
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

#[derive(Default)]
struct State {
    token: Option<String>,
    /// (method, path, token at call time)
    calls: Vec<(String, String, Option<String>)>,
}

#[derive(Clone)]
struct Fake {
    st: Rc<RefCell<State>>,
    answer: Rc<dyn Fn() -> Result<(u16, String), TransportError>>,
}

impl HttpDriver for Fake {
    async fn request(
        &self,
        method: &str,
        path: &str,
        _body: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        let tok = self.st.borrow().token.clone();
        self.st
            .borrow_mut()
            .calls
            .push((method.into(), path.into(), tok));
        (self.answer)()
    }
    fn set_session_token(&self, token: Option<&str>) {
        self.st.borrow_mut().token = token.map(str::to_string);
    }
}

fn run(answer: impl Fn() -> Result<(u16, String), TransportError> + 'static) {
    let st = Rc::new(RefCell::new(State::default()));
    let mut auth = AuthSession::new(Fake {
        st: st.clone(),
        answer: Rc::new(answer),
    });
    auth.adopt_session("tok-123");
    assert!(auth.is_signed_in());
    block_on(auth.sign_out_remote());
    assert!(!auth.is_signed_in());
    assert!(!auth.is_unlocked());
    let s = st.borrow();
    assert_eq!(
        s.calls,
        vec![(
            "POST".into(),
            "/v1/auth/logout".into(),
            Some("tok-123".into())
        )]
    );
    assert_eq!(s.token, None);
}

#[test]
fn signs_out_after_200() {
    run(|| Ok((200, "{}".into())));
}

#[test]
fn signs_out_after_500() {
    run(|| Ok((500, "boom".into())));
}

#[test]
fn signs_out_after_transport_error() {
    run(|| Err(TransportError::Network("down".into())));
}

#[test]
fn signed_out_makes_no_call() {
    let st = Rc::new(RefCell::new(State::default()));
    let mut auth = AuthSession::new(Fake {
        st: st.clone(),
        answer: Rc::new(|| Ok((200, "{}".into()))),
    });
    block_on(auth.sign_out_remote());
    assert!(st.borrow().calls.is_empty());
}
