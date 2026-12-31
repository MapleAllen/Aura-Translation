//! Both shell test binaries exercise their actual adapters against this same
//! loopback endpoint and a private, hidden native Edit selection.
use crate::{AppConfig, Provider};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    thread,
    time::Duration,
};
pub const SOURCE: &str = "  Aura 选区 🦀 = 42  ";
pub const OUTPUT: &str = "映射 42";
pub fn local() -> (AppConfig, String, thread::JoinHandle<()>) {
    let selected = crate::selection::win32::fixture_selection(SOURCE);
    assert_eq!(selected, SOURCE);
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let mut c = AppConfig {
        provider: Provider::Compatible,
        model: "local".into(),
        api_base_url: format!("http://{}/v1", listener.local_addr().unwrap()),
        ..Default::default()
    };
    c.desktop.local_only = true;
    c.recipe.terms = "Aura=极光".into();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut reader = BufReader::new(&mut stream);
        let mut length = 0;
        for line in reader.by_ref().lines() {
            let line = line.unwrap();
            if line.is_empty() {
                break;
            }
            let line = line.to_ascii_lowercase();
            if let Some(size) = line.strip_prefix("content-length: ") {
                length = size.parse().unwrap();
            }
            assert!(!line.starts_with("authorization:"));
        }
        assert!((1..65536).contains(&length));
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        let q: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(q["messages"][1]["content"], SOURCE);
        assert!(q["messages"][0]["content"]
            .as_str()
            .unwrap()
            .contains("Aura=极光"));
        let sse=concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"映射 \"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"42\"}}]}\n\n",
            "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":4,\"completion_tokens\":2,\"total_tokens\":6}}\n\n",
            "data: [DONE]\n\n");
        write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",sse.len(),sse).unwrap();
    });
    (c, selected, server)
}
