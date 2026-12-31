//! Deadlines count application bytes, never polling, flushes or keepalives.
use std::{
    io,
    pin::Pin,
    task::{Context, Poll, ready},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    sync::watch,
    time::{Instant, Sleep, sleep_until},
};

/// A handler cannot extract the underlying transport or reset its lifetime.
/// The registry polls the handler deadline even if no I/O is pending.
pub struct SessionStream<S> {
    inner: S,
    revoked: Option<watch::Receiver<bool>>,
    lifetime: Instant,
    deadline: watch::Sender<Instant>,
    timer: Pin<Box<Sleep>>,
    closing: bool,
}

impl<S> SessionStream<S> {
    pub(crate) fn new(inner: S, start: Instant, revoked: Option<watch::Receiver<bool>>) -> Self {
        let lifetime = start + Duration::from_secs(3600);
        let deadline = lifetime.min(Instant::now() + Duration::from_secs(60));
        Self {
            inner,
            revoked,
            lifetime,
            deadline: watch::channel(deadline).0,
            timer: Box::pin(sleep_until(deadline)),
            closing: false,
        }
    }

    pub(crate) fn deadlines(&self) -> watch::Receiver<Instant> {
        self.deadline.subscribe()
    }

    fn check(&mut self, cx: &mut Context<'_>) -> io::Result<()> {
        if let Some(cancel) = &self.revoked
            && (cancel.has_changed().is_err() || *cancel.borrow())
        {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        if Instant::now() >= self.timer.deadline() || self.timer.as_mut().poll(cx).is_ready() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        Ok(())
    }

    fn progress(&mut self, closing: bool) {
        if self.closing {
            return;
        }
        self.closing = closing;
        let at = if closing {
            self.timer
                .deadline()
                .min(Instant::now() + Duration::from_secs(5))
        } else {
            self.lifetime.min(Instant::now() + Duration::from_secs(60))
        };
        self.timer.as_mut().reset(at);
        self.deadline.send_replace(at);
    }
}

pub(crate) async fn expired(mut deadline: watch::Receiver<Instant>) {
    loop {
        let at = *deadline.borrow_and_update();
        if Instant::now() >= at {
            return;
        }
        tokio::select! {
            result = deadline.changed() => if result.is_err() { return; },
            _ = sleep_until(at) => (),
        }
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for SessionStream<S> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let s = self.get_mut();
        s.check(cx)?;
        let room = buf.remaining();
        ready!(Pin::new(&mut s.inner).poll_read(cx, buf))?;
        if room != 0 {
            s.progress(buf.remaining() == room);
        }
        Poll::Ready(Ok(()))
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for SessionStream<S> {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let s = self.get_mut();
        s.check(cx)?;
        let n = ready!(Pin::new(&mut s.inner).poll_write(cx, buf))?;
        if n > 0 {
            s.progress(false);
        }
        Poll::Ready(Ok(n))
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let s = self.get_mut();
        s.check(cx)?;
        Pin::new(&mut s.inner).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let s = self.get_mut();
        s.check(cx)?;
        s.progress(true);
        Pin::new(&mut s.inner).poll_shutdown(cx)
    }
}
