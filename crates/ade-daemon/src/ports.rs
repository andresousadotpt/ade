//! The browser beside the chat: carries bytes to a port of this computer, and reads none of them.
//! `docs/beside-the-chat.md` is the contract.

use std::io;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Extension;
use axum::extract::{Path, Request, State};
use axum::http::header::{CONNECTION, UPGRADE};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use hyper_util::rt::TokioIo;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

use crate::App;
use crate::agents::lock;
use crate::http::{Failure, ONLY_CONTROLS};
use crate::lines::Line;

/// What the app asks for in `Upgrade`.
const KIND: &str = "ade-port";
const MAX_TUNNELS: usize = 64;
const CONNECT_TIME: Duration = Duration::from_secs(5);
const PIECE: usize = 16 * 1024;

struct Tunnel {
    /// When the last bytes went through.
    last: Mutex<Instant>,
    end: CancellationToken,
}

/// The ways to ports that are open now.
pub struct Ports {
    /// The doors of this server itself.
    own: Vec<u16>,
    open: Mutex<Vec<Arc<Tunnel>>>,
}

impl Ports {
    pub fn new(own: Vec<u16>) -> Self {
        Self {
            own,
            open: Mutex::default(),
        }
    }

    /// When all places are taken, the one that was quiet for the longest time ends. An app that is
    /// gone doesn't always say so, and must not keep its places.
    fn add(&self) -> Arc<Tunnel> {
        let mut open = lock(&self.open);
        if open.len() >= MAX_TUNNELS {
            let quiet = open
                .iter()
                .enumerate()
                .min_by_key(|(_, tunnel)| *lock(&tunnel.last));
            if let Some((at, _)) = quiet {
                open.remove(at).end.cancel();
            }
        }
        let tunnel = Arc::new(Tunnel {
            last: Mutex::new(Instant::now()),
            end: CancellationToken::new(),
        });
        open.push(Arc::clone(&tunnel));
        tunnel
    }

    fn remove(&self, tunnel: &Arc<Tunnel>) {
        lock(&self.open).retain(|open| !Arc::ptr_eq(open, tunnel));
    }
}

/// A tunnel in the list, as long as this is there.
struct Place {
    tunnel: Arc<Tunnel>,
    app: Arc<App>,
}

impl Drop for Place {
    fn drop(&mut self) {
        self.app.ports.remove(&self.tunnel);
    }
}

/// `GET /port/{port}` with `Upgrade: ade-port`. After the answer 101, every byte goes to that port.
pub async fn open(
    State(app): State<Arc<App>>,
    Path(port): Path<u16>,
    line: Option<Extension<Arc<Line>>>,
    mut request: Request,
) -> Result<Response, Failure> {
    if app.client {
        return Err(Failure(StatusCode::CONFLICT, ONLY_CONTROLS.to_owned()));
    }
    if !asks_for_it(request.headers()) {
        return Err(Failure(
            StatusCode::UPGRADE_REQUIRED,
            format!("this needs Upgrade: {KIND}"),
        ));
    }
    if port == 0 || app.ports.own.contains(&port) || app.schedules.port() == Some(port) {
        let text = "this port belongs to ADE itself";
        return Err(Failure(StatusCode::FORBIDDEN, text.to_owned()));
    }
    // Before the connection to the port, so that a flood can't open more than these. The place is free
    // again when the app gives up, which ends this function.
    let place = Place {
        tunnel: app.ports.add(),
        app: Arc::clone(&app),
    };
    let near = tokio::select! {
        near = connect(port) => near,
        () = place.tunnel.end.cancelled() => None,
    };
    let Some(near) = near else {
        let text = format!("nothing answers on port {port}");
        return Err(Failure(StatusCode::BAD_GATEWAY, text));
    };
    let _ = near.set_nodelay(true);
    let upgrade = hyper::upgrade::on(&mut request);
    // What this app may do here can end before the tunnel does.
    let right = line.map(|Extension(line)| line.right());
    let (cut, tasks) = (app.cut_signal(), app.tasks.clone());
    tasks.spawn(async move {
        let tunnel = &place.tunnel;
        let carry = async {
            // An error means that the app is gone. The port notices it, because `near` closes.
            if let Ok(far) = upgrade.await {
                let _ = carry(TokioIo::new(far), near, tunnel).await;
            }
        };
        tokio::select! {
            biased;
            () = cut.cancelled() => {}
            () = tunnel.end.cancelled() => {}
            () = async {
                match right {
                    Some(right) => right.cancelled().await,
                    None => std::future::pending().await,
                }
            } => {}
            () = carry => {}
        }
    });
    Ok((
        StatusCode::SWITCHING_PROTOCOLS,
        [(CONNECTION, "upgrade"), (UPGRADE, KIND)],
    )
        .into_response())
}

fn asks_for_it(headers: &HeaderMap) -> bool {
    headers
        .get(UPGRADE)
        .is_some_and(|kind| kind.as_bytes().eq_ignore_ascii_case(KIND.as_bytes()))
}

/// Some programs listen only on the address of IPv6.
async fn connect(port: u16) -> Option<TcpStream> {
    let connect = async {
        match TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await {
            Ok(stream) => Ok(stream),
            Err(_) => TcpStream::connect((Ipv6Addr::LOCALHOST, port)).await,
        }
    };
    timeout(CONNECT_TIME, connect).await.ok()?.ok()
}

/// Until both sides have said everything.
async fn carry(
    far: impl AsyncRead + AsyncWrite,
    near: TcpStream,
    tunnel: &Tunnel,
) -> io::Result<()> {
    let (far_read, far_write) = tokio::io::split(far);
    let (near_read, near_write) = near.into_split();
    tokio::try_join!(
        pass(far_read, near_write, tunnel),
        pass(near_read, far_write, tunnel)
    )?;
    Ok(())
}

async fn pass(
    mut from: impl AsyncRead + Unpin,
    mut to: impl AsyncWrite + Unpin,
    tunnel: &Tunnel,
) -> io::Result<()> {
    let mut piece = vec![0; PIECE];
    loop {
        let read = from.read(&mut piece).await?;
        *lock(&tunnel.last) = Instant::now();
        if read == 0 {
            return to.shutdown().await;
        }
        to.write_all(&piece[..read]).await?;
        to.flush().await?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_quietest_should_make_room() {
        let ports = Ports::new(vec![]);
        let open: Vec<_> = (0..MAX_TUNNELS).map(|_| ports.add()).collect();
        let start = *lock(&open[1].last);
        for (i, tunnel) in open.iter().enumerate() {
            let quiet = if i == 1 { 0 } else { 1 + i as u64 };
            *lock(&tunnel.last) = start + Duration::from_secs(quiet);
        }
        let new = ports.add();
        let ended = open.iter().map(|tunnel| tunnel.end.is_cancelled());
        assert_eq!(ended.filter(|ended| *ended).count(), 1);
        assert!(open[1].end.is_cancelled() && !new.end.is_cancelled());
        ports.remove(&new);
        assert_eq!(lock(&ports.open).len(), MAX_TUNNELS - 1);
    }
}
