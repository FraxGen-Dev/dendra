use dendra_core::proto::Response;
use dendra_core::t;

use crate::session::Sessions;

use super::{board_lock, change, open, push_and_reload};

pub(crate) fn set(sessions: &Sessions, number: u32, service: &str) -> Response {
    let mut r = (|| {
        let _g = board_lock();
        let (board, today) = open(sessions)?;
        let service = service.trim();
        if !service.is_empty() && sessions.store().service(service)?.is_none() {
            return Err(t!("등록되지 않은 서비스입니다: {s}", s = service));
        }
        board
            .set_service(number, Some(service), &sessions.me_name(), &today)
            .map(change)
    })()
    .unwrap_or_else(|message| Response::Error { message });
    if !matches!(r, Response::Error { .. }) {
        push_and_reload(sessions, &mut r);
        sessions.notify_change();
    }
    r
}
