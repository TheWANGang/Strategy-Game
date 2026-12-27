//! Scenarios every backend must pass, against the server in `server.rs`.
//!
//! `native.rs` and `web.rs` run each of them.

#![allow(clippy::unwrap_used)]

use std::sync::{Arc, Mutex, OnceLock, Weak};

use bytes::Bytes;
use transport_ws::{
    CLOSE_TIMEOUT, Error, MAX_BUFFERED_BYTES, MAX_MESSAGE_BYTES, Socket, SocketConfig,
    SocketHandler, WebSocket,
};

/// Make a test of every scenario, with this attribute.
macro_rules! all_scenarios {
    (#[$($test:tt)*]) => {
        $crate::common::all_scenarios!(@each [$($test)*]
            messages_arrive_in_order
            a_message_can_be_as_large_as_the_limit
            a_full_buffer_refuses_and_then_has_room
            closing_sends_what_is_queued
            dropping_closes_and_sends_what_is_queued
            the_server_can_close
            a_lost_connection_is_an_error
            a_text_message_is_an_error_and_the_connection_goes_on
            a_message_over_the_limit_ends_the_connection
            a_message_sent_at_once_arrives
            a_handler_can_reply_and_close
            a_server_that_ignores_closing_is_left
            failing_to_connect_never_calls_the_handler
            giving_up_on_connecting_never_calls_the_handler
        );
    };
    (@each $test:tt $($name:ident)*) => {
        $($crate::common::all_scenarios!(@one $test $name);)*
    };
    (@one [$($test:tt)*] $name:ident) => {
        #[$($test)*]
        async fn $name() {
            run(|url| async move { $crate::common::$name(&url).await }).await;
        }
    };
}
pub(crate) use all_scenarios;

#[cfg(not(target_arch = "wasm32"))]
async fn sleep_ms(ms: u32) {
    tokio::time::sleep(std::time::Duration::from_millis(u64::from(ms))).await;
}

#[cfg(target_arch = "wasm32")]
async fn sleep_ms(ms: u32) {
    use wasm_bindgen::JsCast;
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        let set_timeout: js_sys::Function =
            js_sys::Reflect::get(&js_sys::global(), &"setTimeout".into())
                .unwrap()
                .unchecked_into();
        set_timeout
            .call2(&js_sys::global(), &resolve, &ms.into())
            .unwrap();
    });
    wasm_bindgen_futures::JsFuture::from(promise).await.unwrap();
}

/// Wait until `done`, or fail after 15 seconds.
async fn until(what: &str, mut done: impl FnMut() -> bool) {
    for _ in 0..1500 {
        if done() {
            return;
        }
        sleep_ms(10).await;
    }
    panic!("timed out waiting for: {what}");
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Message(Bytes),
    Writable,
    Error(Error),
    Close,
}

/// Keeps every call its handler gets.
#[derive(Debug, Clone, Default)]
pub struct Log(Arc<Mutex<Vec<Event>>>);

impl Log {
    fn push(&self, event: Event) {
        self.0.lock().unwrap().push(event);
    }

    fn all(&self) -> Vec<Event> {
        self.0.lock().unwrap().clone()
    }

    fn len(&self) -> usize {
        self.0.lock().unwrap().len()
    }

    fn has(&self, event: &Event) -> bool {
        self.0.lock().unwrap().contains(event)
    }
}

impl SocketHandler for Log {
    fn on_message(&self, message: Bytes) {
        self.push(Event::Message(message));
    }

    fn on_writable(&self) {
        self.push(Event::Writable);
    }

    fn on_error(&self, error: Error) {
        self.push(Event::Error(error));
    }

    fn on_close(&self) {
        self.push(Event::Close);
    }
}

async fn connect(url: &str, path: &str) -> (WebSocket, Log) {
    let log = Log::default();
    let config = SocketConfig::new(format!("{url}{path}"));
    let socket = WebSocket::connect(&config, log.clone()).await.unwrap();
    (socket, log)
}

/// How many messages the server got at `/tally/NAME` or `/slow/NAME`.
async fn count(url: &str, name: &str) -> usize {
    let (_socket, log) = connect(url, &format!("/count/{name}")).await;
    until("the count", || log.len() > 0).await;
    let Event::Message(count) = log.all().remove(0) else {
        panic!("{log:?}");
    };
    std::str::from_utf8(&count).unwrap().parse().unwrap()
}

pub async fn messages_arrive_in_order(url: &str) {
    let (socket, log) = connect(url, "/echo").await;
    assert!(socket.is_open());
    let sent: Vec<Bytes> = (0..2000_u32)
        // The first is empty, which is a message too.
        .map(|number| Bytes::from(number.to_be_bytes().repeat(number as usize % 5)))
        .collect();
    for message in &sent {
        socket.send(message.clone()).unwrap();
    }
    until("every message", || log.len() == sent.len()).await;
    socket.close().await;
    let mut expected: Vec<Event> = sent.into_iter().map(Event::Message).collect();
    expected.push(Event::Close);
    // Without printing thousands of messages if it fails.
    let same = log.all() == expected;
    assert!(same, "messages differ");
    assert!(!socket.is_open());
    assert_eq!(socket.send(Bytes::new()), Err(Error::Closed));
    // Again, which has nothing left to do.
    socket.close().await;
    assert_eq!(log.len(), expected.len());
}

pub async fn a_message_can_be_as_large_as_the_limit(url: &str) {
    let (socket, log) = connect(url, "/echo").await;
    let size = MAX_MESSAGE_BYTES + 1;
    assert_eq!(
        socket.send(vec![1; size].into()),
        Err(Error::MessageTooLarge { size })
    );
    let largest = Bytes::from(vec![2; MAX_MESSAGE_BYTES]);
    socket.send(largest.clone()).unwrap();
    until("the largest message", || log.len() > 0).await;
    let same = log.all() == [Event::Message(largest)];
    assert!(same, "the message differs");
}

pub async fn a_full_buffer_refuses_and_then_has_room(url: &str) {
    let (socket, log) = connect(url, "/slow/full").await;
    let message = Bytes::from(vec![3; MAX_MESSAGE_BYTES]);
    let mut sent = 0;
    // The network takes some before the buffer fills.
    let refused = loop {
        match socket.send(message.clone()) {
            Ok(()) => sent += 1,
            Err(error) => break error,
        }
        assert!(sent < 2000, "the buffer never fills");
        if sent % 8 == 0 {
            sleep_ms(1).await;
        }
    };
    assert_eq!(refused, Error::BufferFull);
    assert!(socket.buffered_amount() <= MAX_BUFFERED_BYTES);
    assert_eq!(socket.send(message.clone()), Err(Error::BufferFull));
    assert_eq!(log.all(), []);

    until("room in the buffer", || log.has(&Event::Writable)).await;
    socket.send(message).unwrap();
    socket.close().await;
    assert_eq!(log.all(), [Event::Writable, Event::Close]);
    assert_eq!(count(url, "full").await, sent + 1);
}

pub async fn closing_sends_what_is_queued(url: &str) {
    let (socket, log) = connect(url, "/tally/close").await;
    for _ in 0..200 {
        socket.send(vec![4; 5000].into()).unwrap();
    }
    socket.close().await;
    assert_eq!(log.all(), [Event::Close]);
    assert_eq!(count(url, "close").await, 200);
}

pub async fn dropping_closes_and_sends_what_is_queued(url: &str) {
    let (socket, log) = connect(url, "/tally/drop").await;
    for _ in 0..200 {
        socket.send(vec![5; 5000].into()).unwrap();
    }
    drop(socket);
    until("the last call", || log.has(&Event::Close)).await;
    assert_eq!(log.all(), [Event::Close]);
    assert_eq!(count(url, "drop").await, 200);
    released(Arc::downgrade(&log.0), log).await;
}

pub async fn the_server_can_close(url: &str) {
    let (socket, log) = connect(url, "/bye").await;
    socket.send(Bytes::from_static(b"go")).unwrap();
    until("the close", || log.len() > 0).await;
    assert_eq!(log.all(), [Event::Close]);
    assert!(!socket.is_open());
    assert_eq!(socket.send(Bytes::new()), Err(Error::Closed));
    socket.close().await;
    assert_eq!(log.all(), [Event::Close]);
}

pub async fn a_lost_connection_is_an_error(url: &str) {
    let (socket, log) = connect(url, "/lost").await;
    socket.send(Bytes::from_static(b"go")).unwrap();
    until("the close", || log.has(&Event::Close)).await;
    let events = log.all();
    assert!(
        matches!(&events[..], [Event::Error(Error::Backend(_)), Event::Close]),
        "{events:?}"
    );
    assert!(!socket.is_open());
}

pub async fn a_text_message_is_an_error_and_the_connection_goes_on(url: &str) {
    let (socket, log) = connect(url, "/text").await;
    let message = Bytes::from_static(b"still here");
    socket.send(message.clone()).unwrap();
    until("the echo", || log.len() == 2).await;
    let events = log.all();
    assert!(
        matches!(&events[..], [Event::Error(Error::Backend(_)), Event::Message(echo)] if *echo == message),
        "{events:?}"
    );
}

pub async fn a_message_over_the_limit_ends_the_connection(url: &str) {
    let (_socket, log) = connect(url, "/huge").await;
    until("the close", || log.has(&Event::Close)).await;
    let size = MAX_MESSAGE_BYTES + 1;
    assert_eq!(
        log.all(),
        [Event::Error(Error::MessageTooLarge { size }), Event::Close]
    );
}

pub async fn a_message_sent_at_once_arrives(url: &str) {
    let (_socket, log) = connect(url, "/greet").await;
    until("the greeting", || log.len() > 0).await;
    assert_eq!(log.all(), [Event::Message(Bytes::from_static(b"welcome"))]);
}

/// Counts to three with an echoing server, then drops its own socket.
struct Counter {
    socket: Arc<Mutex<Option<WebSocket>>>,
    log: Log,
}

impl SocketHandler for Counter {
    fn on_message(&self, message: Bytes) {
        self.log.push(Event::Message(message.clone()));
        let mut socket = self.socket.lock().unwrap();
        if message[0] < 3 {
            let next = Bytes::from(vec![message[0] + 1]);
            socket.as_ref().unwrap().send(next).unwrap();
        } else {
            *socket = None;
        }
    }

    fn on_close(&self) {
        self.log.push(Event::Close);
    }
}

pub async fn a_handler_can_reply_and_close(url: &str) {
    let log = Log::default();
    #[allow(clippy::arc_with_non_send_sync)] // in a browser, which has one thread
    let own = Arc::new(Mutex::new(None));
    let handler = Counter {
        socket: Arc::clone(&own),
        log: log.clone(),
    };
    let config = SocketConfig::new(format!("{url}/echo"));
    let socket = WebSocket::connect(&config, handler).await.unwrap();
    {
        let mut own = own.lock().unwrap();
        socket.send(Bytes::from_static(&[1])).unwrap();
        *own = Some(socket);
    }
    until("the close", || log.has(&Event::Close)).await;
    let message = |number: u8| Event::Message(vec![number].into());
    assert_eq!(
        log.all(),
        [message(1), message(2), message(3), Event::Close]
    );
}

pub async fn a_server_that_ignores_closing_is_left(url: &str) {
    let (socket, log) = connect(url, "/mute").await;
    let waited = Arc::new(OnceLock::new());
    let close = async {
        socket.close().await;
        waited.set(()).unwrap();
    };
    // Well past the limit, and well short of what the server takes.
    let limit = async {
        let ms = u32::try_from(CLOSE_TIMEOUT.as_millis()).unwrap();
        sleep_ms(ms + 3000).await;
        assert!(waited.get().is_some(), "still closing");
    };
    both(close, limit).await;
    assert_eq!(log.all(), [Event::Close]);
}

/// Run two futures at the same time.
async fn both(a: impl Future<Output = ()>, b: impl Future<Output = ()>) {
    let (mut a, mut b) = (std::pin::pin!(a), std::pin::pin!(b));
    let (mut a_done, mut b_done) = (false, false);
    std::future::poll_fn(|context| {
        a_done = a_done || a.as_mut().poll(context).is_ready();
        b_done = b_done || b.as_mut().poll(context).is_ready();
        if a_done && b_done {
            std::task::Poll::Ready(())
        } else {
            std::task::Poll::Pending
        }
    })
    .await;
}

pub async fn failing_to_connect_never_calls_the_handler(url: &str) {
    let log = Log::default();
    let try_url = async |url: &str| {
        WebSocket::connect(&SocketConfig::new(url), log.clone())
            .await
            .unwrap_err()
    };
    for bad in ["http://127.0.0.1/", "127.0.0.1", "", "ws://"] {
        let error = try_url(bad).await;
        assert!(matches!(error, Error::InvalidConfig(_)), "{bad}: {error}");
    }
    // Nothing listens on the second.
    for unreachable in [&format!("{url}/refuse"), "ws://127.0.0.1:9"] {
        let error = try_url(unreachable).await;
        assert!(matches!(error, Error::Backend(_)), "{unreachable}: {error}");
    }
    sleep_ms(50).await;
    assert_eq!(log.all(), []);
    released(Arc::downgrade(&log.0), log).await;
}

pub async fn giving_up_on_connecting_never_calls_the_handler(url: &str) {
    let log = Log::default();
    let config = SocketConfig::new(format!("{url}/hang"));
    {
        let mut connecting = Box::pin(WebSocket::connect(&config, log.clone()));
        // Long enough to be waiting for the server's answer.
        for _ in 0..20 {
            std::future::poll_fn(|context| {
                assert!(connecting.as_mut().poll(context).is_pending());
                std::task::Poll::Ready(())
            })
            .await;
            sleep_ms(10).await;
        }
    }
    sleep_ms(50).await;
    assert_eq!(log.all(), []);
    released(Arc::downgrade(&log.0), log).await;
}

/// Check that nothing but `log` holds the handler any more.
async fn released(weak: Weak<Mutex<Vec<Event>>>, log: Log) {
    drop(log);
    until("the handler to be dropped", || weak.strong_count() == 0).await;
}
