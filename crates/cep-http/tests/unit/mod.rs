use super::*;
use std::cell::Cell;
use std::io::{self, Read};
use std::net::SocketAddr;

// Allow a bounded number of real accepts before simulating a fatal
// listener error. Other tests and worker threads keep their own state.
thread_local! {
    static FAIL_ACCEPT: Cell<Option<usize>> = const { Cell::new(None) };
}

pub(super) fn accept(listener: &TcpListener) -> io::Result<(TcpStream, SocketAddr)> {
    if let Some(remaining) = FAIL_ACCEPT.get() {
        if remaining == 0 {
            FAIL_ACCEPT.set(None);
            return Err(io::Error::other("listener failed"));
        }
        FAIL_ACCEPT.set(Some(remaining - 1));
    }
    listener.accept()
}

#[test]
fn server_binds_and_joins_workers_on_listener_failure() {
    let mut log = Vec::new();
    FAIL_ACCEPT.set(Some(1));
    let cfg = ServerConfig::default();
    assert_eq!(run_server_with_config("127.0.0.1", "0", cfg, &mut log), 0);
    assert_eq!(FAIL_ACCEPT.get(), None);
    assert!(String::from_utf8(log)
        .unwrap()
        .contains("workers=4, cors=false"));
}

#[test]
fn server_reports_bind_failure() {
    let occupied = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = occupied.local_addr().unwrap().port().to_string();
    let mut log = Vec::new();
    assert_eq!(
        run_server_with_config("127.0.0.1", &port, ServerConfig::default(), &mut log),
        1
    );
    assert!(String::from_utf8(log).unwrap().contains(&port));
}

#[test]
fn poisoned_queue_stops_worker() {
    let (_tx, rx) = mpsc::sync_channel(1);
    let queue = Mutex::new(rx);
    let result = std::panic::catch_unwind(|| {
        let _guard = queue.lock().unwrap();
        panic!("worker failed while holding the queue lock");
    });
    assert!(result.is_err());
    assert!(next_client(&queue).is_none());
}

#[test]
fn accept_stops_when_workers_disconnect() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (tx, rx) = mpsc::sync_channel(1);
    FAIL_ACCEPT.set(Some(1));
    accept_clients(&listener, &AtomicBool::new(false), &tx);
    let accepted = rx.try_recv().unwrap();
    drop(accepted);
    assert_eq!(client.read(&mut [0]).unwrap(), 0);

    let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    drop(rx);
    accept_clients(&listener, &AtomicBool::new(false), &tx);
    assert_eq!(client.read(&mut [0]).unwrap(), 0);
}

#[test]
fn response_propagates_short_writes_at_every_byte() {
    let send = |mut sink: &mut [u8]| -> io::Result<usize> {
        let capacity = sink.len();
        routes::send_response(
            &mut sink,
            "200 OK",
            "text/plain",
            "hello",
            false,
            false,
            true,
            Some("\"tag\""),
            Some("no-cache"),
        )?;
        Ok(capacity - sink.len())
    };
    let mut full = [0; 512];
    let len = send(&mut full).unwrap();
    let full = &full[..len];
    assert!(full.ends_with(b"\r\n\r\nhello"));
    let mut headers = [0; 512];
    let mut sink = &mut headers[..];
    routes::send_response(
        &mut sink,
        "200 OK",
        "text/plain",
        "",
        true,
        true,
        false,
        None,
        None,
    )
    .unwrap();
    assert!(std::str::from_utf8(&headers)
        .unwrap()
        .contains("Connection: keep-alive"));
    for size in 0..full.len() {
        let mut buf = vec![0; size];
        assert_eq!(send(&mut buf).unwrap_err().kind(), io::ErrorKind::WriteZero);
        assert_eq!(buf, full[..size]);
    }
}

struct Client {
    input: &'static [u8],
    output: Vec<u8>,
    broken: bool,
}

impl Read for Client {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.input.read(buf)
    }
}

impl Write for Client {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.broken {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        self.output.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn keep_alive_stops_on_write_error_or_eof() {
    for broken in [false, true] {
        let state = SharedState::new(ServerConfig::default());
        let mut client = Client {
            input: b"GET /health HTTP/1.1\r\n\r\nGET /health HTTP/1.1\r\n\r\n",
            output: Vec::new(),
            broken,
        };
        routes::serve_stream(&mut client, &state, &mut None);
        let responses = String::from_utf8(client.output).unwrap();
        assert_eq!(
            responses.matches("200 OK").count(),
            if broken { 0 } else { 2 }
        );
        assert_eq!(
            state.metrics.requests.load(Ordering::Relaxed),
            if broken { 1 } else { 2 }
        );
    }
}
