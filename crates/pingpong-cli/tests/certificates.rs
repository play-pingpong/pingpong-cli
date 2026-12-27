//! Certificates of your own, against a local TLS server

mod server;

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;

use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair};
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
use rustls::server::WebPkiClientVerifier;
use rustls::{RootCertStore, ServerConfig, ServerConnection, StreamOwned};
use server::{Folder, outcome, outcome_at};

/// A certificate authority of a company, with a certificate for the server and one for a client
struct Company {
    ca: (String, CertificateDer<'static>),
    server: (CertificateDer<'static>, KeyPair),
    client: (String, String),
}

fn company() -> Company {
    let mut params = CertificateParams::new(Vec::new()).unwrap();
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    let key = KeyPair::generate().unwrap();
    let ca = params.self_signed(&key).unwrap();
    let issuer = Issuer::new(params, key);
    let issue = |name: &str| {
        let key = KeyPair::generate().unwrap();
        let params = CertificateParams::new(vec![name.to_string()]).unwrap();
        (params.signed_by(&key, &issuer).unwrap(), key)
    };
    let (server, server_key) = issue("127.0.0.1");
    let (client, client_key) = issue("client");
    Company {
        ca: (ca.pem(), ca.der().clone()),
        server: (server.der().clone(), server_key),
        client: (client.pem(), client_key.serialize_pem()),
    }
}

/// Answers every request with `{}`, and gives its url. With `asks`, only a client with a certificate gets in.
fn serve(company: &Company, asks: bool) -> String {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let builder = ServerConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .unwrap();
    let builder = if asks {
        let mut roots = RootCertStore::empty();
        roots.add(company.ca.1.clone()).unwrap();
        let verifier = WebPkiClientVerifier::builder_with_provider(Arc::new(roots), provider);
        builder.with_client_cert_verifier(verifier.build().unwrap())
    } else {
        builder.with_no_client_auth()
    };
    let key = PrivatePkcs8KeyDer::from(company.server.1.serialize_der());
    let config = Arc::new(
        builder
            .with_single_cert(vec![company.server.0.clone()], key.into())
            .unwrap(),
    );
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("https://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            answer(config.clone(), stream.unwrap());
        }
    });
    url
}

fn answer(config: Arc<ServerConfig>, stream: TcpStream) {
    let mut tls = StreamOwned::new(ServerConnection::new(config).unwrap(), stream);
    if tls.read(&mut [0; 4096]).is_ok() {
        let _ =
            tls.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}");
        tls.conn.send_close_notify();
        let _ = tls.flush();
    }
}

#[test]
fn every_command_trusts_a_company_and_shows_its_certificate() {
    let company = company();
    let (url, asking) = (serve(&company, false), serve(&company, true));
    let both = format!("{}{}", company.client.0, company.client.1);
    let request = format!("http: {{ method: GET, url: '{asking}' }}");
    let collection =
        format!(r#"{{"name":"c","requests":[{{"name":"a","method":"GET","url":"{asking}"}}]}}"#);
    let folder = Folder::new(&[
        ("ca.pem", &company.ca.0),
        ("cert.pem", &company.client.0),
        ("key.pem", &company.client.1),
        ("both.pem", &both),
        ("c.json", &collection),
        ("project/opencollection.yml", "opencollection: 1.0.0"),
        ("project/one.yml", &request),
    ]);
    let file = |name: &str| folder.0.join(name).display().to_string();
    let (ca, cert, key) = (file("ca.pem"), file("cert.pem"), file("key.pem"));
    let (project, json) = (file("project"), file("c.json"));
    let own = ["--cacert", &ca, "--cert", &cert, "--key", &key];

    let commands: [&[&str]; 6] = [
        &["send", "GET", &asking],
        &["send", "GET", &asking, "-c", "2"],
        &["load", &asking, "-n", "2"],
        &["run", &project],
        &["collection:run", &json, "--file"],
        &["curl", &asking],
    ];
    for command in commands {
        let (code, text) = outcome(&[command, &own].concat());
        assert_eq!(code, 0, "{command:?}: {text}");
        // Without them nothing gets through
        let (code, text) = outcome(command);
        assert_eq!(code, 1, "{command:?}: {text}");
    }
    let (code, text) = outcome(&[
        "collection:run",
        &json,
        "--file",
        "--load",
        "-n",
        "1",
        "--cacert",
        &ca,
        "--cert",
        &file("both.pem"),
    ]);
    assert_eq!(code, 0, "{text}");

    // curl has -E, and finds the key in the same file
    assert_eq!(
        outcome(&["curl", &asking, "--cacert", &ca, "-E", &file("both.pem")]).0,
        0
    );
    assert_eq!(outcome(&["send", "GET", &url, "--cacert", &ca]).0, 0);
    assert_eq!(outcome(&["send", "GET", &url]).0, 1);
}

#[test]
fn a_certificate_that_can_not_be_used_is_said_in_words() {
    let (one, other) = (company(), company());
    let folder = Folder::new(&[
        ("cert.pem", &one.client.0),
        ("key.pem", &one.client.1),
        ("other.pem", &other.client.1),
        ("text.pem", "hello"),
    ]);
    let file = |name: &str| folder.0.join(name).display().to_string();
    let (cert, key, text_file) = (file("cert.pem"), file("key.pem"), file("text.pem"));
    let other = file("other.pem");
    let missing = file("missing.pem");
    let failing: [(&[&str], &str); 6] = [
        (&["--cacert", &missing], "missing.pem"),
        (&["--cacert", &text_file], "text.pem: No certificate"),
        (&["--cert", &key], "key.pem: No certificate"),
        (&["--cert", &cert], "cert.pem: No private key"),
        (
            &["--cert", &cert, "--key", &text_file],
            "text.pem: No private key",
        ),
        (
            &["--cert", &cert, "--key", &other],
            "can't be used together",
        ),
    ];
    for (options, reason) in failing {
        let command = [&["send", "GET", "http://127.0.0.1:9"], options].concat();
        let (code, text) = outcome_at(&folder, &command, "");
        assert!(code == 1 && text.contains(reason), "{options:?}: {text}");
    }
    assert_eq!(
        outcome(&["send", "GET", "http://127.0.0.1:9", "--key", &key]).0,
        2
    );
}
