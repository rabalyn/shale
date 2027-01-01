//! A git server over http for the tests: each request goes to the `git http-backend` of the installed git, with a login when the test wants one.

use super::*;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;

pub(crate) struct HttpServer {
    /// `http://127.0.0.1:<port>`
    pub address: String,
    /// `<path> <Authorization header>` of each request that had one
    pub logins: Arc<Mutex<Vec<String>>>,
}

pub(crate) fn basic(user: &str, password: &str) -> String {
    format!("Basic {}", crate::encoding::base64_encode(format!("{user}:{password}").as_bytes()))
}

impl HttpServer {
    /// Serve the repositories below `root` for the life of the test program, to everybody or to who sends the header `wants`.
    pub fn start(root: &Path, wants: Option<String>) -> HttpServer {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let (logins, wants, root) = (Arc::new(Mutex::new(vec![])), Arc::new(wants), root.to_path_buf());
        let (seen, let_in) = (Arc::clone(&logins), wants);
        std::thread::spawn(move || {
            for stream in listener.incoming().map_while(Result::ok) {
                let (seen, let_in, root) = (Arc::clone(&seen), Arc::clone(&let_in), root.clone());
                std::thread::spawn(move || answer(stream, &root, &seen, let_in.as_ref().as_ref()));
            }
        });
        HttpServer { address, logins }
    }
}

fn answer(mut stream: TcpStream, root: &Path, seen: &Mutex<Vec<String>>, wants: Option<&String>) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let words: Vec<String> = line.split_whitespace().map(str::to_string).collect();
    let [method, target, ..] = &words[..] else { return Ok(()) };
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let mut headers = std::collections::HashMap::new();
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header)? == 0 || header.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_string());
        }
    }
    let header = |name: &str| headers.get(name).cloned().unwrap_or_default();
    let mut body = vec![0; header("content-length").parse().unwrap_or(0)];
    reader.read_exact(&mut body)?;
    let login = headers.get("authorization");
    seen.lock().unwrap().extend(login.map(|l| format!("{path} {l}")));
    if wants.is_some_and(|w| login != Some(w)) {
        return write!(stream, "HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"test\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    }
    let mut git = crate::program::unconfined("git", crate::program::Why::TestOnly);
    git.args(["-c", "http.receivepack=true", "http-backend"]).env("GIT_PROJECT_ROOT", root).env("GIT_HTTP_EXPORT_ALL", "1").env("PATH_INFO", path).env("QUERY_STRING", query).env("REQUEST_METHOD", method);
    git.env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", if cfg!(windows) { "NUL" } else { "/dev/null" }).env("REMOTE_ADDR", "127.0.0.1");
    git.env("CONTENT_TYPE", header("content-type")).env("CONTENT_LENGTH", body.len().to_string()).env("HTTP_CONTENT_ENCODING", header("content-encoding")).env("GIT_PROTOCOL", header("git-protocol"));
    git.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = crate::program::spawn(&mut git)?;
    let mut stdin = child.stdin.take().unwrap();
    let feeds = std::thread::spawn(move || stdin.write_all(&body));
    let out = child.wait_with_output()?;
    let _ = feeds.join();
    let end = out.stdout.windows(4).position(|w| w == b"\r\n\r\n").unwrap_or(0);
    let head = String::from_utf8_lossy(&out.stdout[..end]).into_owned();
    let status = head.lines().find_map(|l| l.strip_prefix("Status: ")).unwrap_or("200 OK").to_string();
    let content = out.stdout.get(end + 4..).unwrap_or_default();
    write!(stream, "HTTP/1.1 {status}\r\n")?;
    for l in head.lines().filter(|l| !l.starts_with("Status: ")) {
        write!(stream, "{l}\r\n")?;
    }
    write!(stream, "Content-Length: {}\r\nConnection: close\r\n\r\n", content.len())?;
    stream.write_all(content)
}
