//! What the network calls refuse

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpListener;

use flate2::Compression;
use flate2::write::GzEncoder;
use pingpong_core::*;

/// Answers one request with these headers and this body, and gives its url
fn server(headers: &'static str, body: Vec<u8>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let _ = stream.read(&mut [0; 4096]);
        let head = format!(
            "HTTP/1.1 200 OK\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let _ = stream.write_all(head.as_bytes());
        // The client hangs up when it has had enough
        let _ = stream.write_all(&body);
    });
    url
}

fn get(url: String) -> Result<Incoming> {
    let client = Client::new("test", None, None, false, &Certificates::default()).unwrap();
    client.send(&Outgoing {
        method: "GET".into(),
        url,
        headers: BTreeMap::new(),
        body: None,
        timeout: 60000,
        follow_redirects: true,
        max_redirects: 5,
    })
}

#[test]
fn an_answer_larger_than_100_mb_is_an_error() {
    let zipped = |length: usize| {
        let mut zip = GzEncoder::new(Vec::new(), Compression::fast());
        zip.write_all(&vec![0; length]).unwrap();
        zip.finish().unwrap()
    };
    let gzip = "Content-Encoding: gzip\r\n";
    for url in [
        server("", vec![0; 100_000_001]),
        server(gzip, zipped(100_000_001)),
    ] {
        assert_eq!(get(url).err().unwrap(), "The answer is larger than 100 MB");
    }
    assert_eq!(
        get(server(gzip, zipped(100_000_000))).unwrap().body.len(),
        100_000_000
    );
}
