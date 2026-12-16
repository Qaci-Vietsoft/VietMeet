//! Single-instance forwarding of `vietmeet://join/{code}` (M8). The first instance listens on a
//! loopback port recorded in `<data dir>/instance.port`; a second one started by the OS for a
//! deep link sends the link there and exits. Only text that parses as a join target is used.
use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use crate::meetings::parse_join_target;

fn port_file(data_dir: &Path) -> PathBuf {
    data_dir.join("instance.port")
}

/// Send `link` to the running instance of this data directory; false when there is none.
pub fn forward(data_dir: &Path, link: &str) -> bool {
    let Some(port) = std::fs::read_to_string(port_file(data_dir))
        .ok()
        .and_then(|p| p.trim().parse::<u16>().ok())
    else {
        return false;
    };
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(500)) else {
        return false;
    };
    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
    writeln!(stream, "{link}").is_ok()
}

/// Become the instance that receives forwarded links. `None` when the port cannot be opened.
pub fn listen(data_dir: &Path, repaint: impl Fn() + Send + 'static) -> Option<Receiver<String>> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).ok()?;
    let port = listener.local_addr().ok()?.port();
    std::fs::create_dir_all(data_dir).ok()?;
    std::fs::write(port_file(data_dir), port.to_string()).ok()?;
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
            let mut line = String::new();
            // One short line per connection; anything else is ignored.
            if BufReader::new(std::io::Read::take(stream, 512))
                .read_line(&mut line)
                .is_ok()
                && parse_join_target(&line).is_some()
                && tx.send(line.trim().to_owned()).is_ok()
            {
                repaint();
            }
        }
    });
    Some(rx)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "vietmeet-single-{name}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_second_instance_forwards_the_link_to_the_first() {
        let d = dir("forward");
        assert!(
            !forward(&d, "vietmeet://join/abc12345"),
            "nobody listens yet"
        );
        let rx = listen(&d, || {}).unwrap();
        assert!(forward(&d, "vietmeet://join/abc12345"));
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(2)).unwrap(),
            "vietmeet://join/abc12345"
        );
        // Text that is not a join target is dropped.
        assert!(forward(&d, "rm -rf /"));
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_stale_port_file_means_no_instance() {
        let d = dir("stale");
        std::fs::write(port_file(&d), "1").unwrap();
        assert!(!forward(&d, "vietmeet://join/abc12345"));
        let _ = std::fs::remove_dir_all(d);
    }
}
