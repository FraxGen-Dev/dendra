use std::sync::Mutex;

use dendra_core::personal::scan::Home;
use dendra_core::personal::{self, Ctx, Op, View};
use dendra_core::proto::Response;
use dendra_core::t;

use crate::session::Sessions;

static LOCK: Mutex<()> = Mutex::new(());

pub fn handle(sessions: &Sessions, op: &Op) -> Response {
    match run(sessions, op) {
        Ok(view) => Response::Personal {
            view: Box::new(view),
        },
        Err(message) => Response::Error { message },
    }
}

fn run(sessions: &Sessions, op: &Op) -> Result<View, String> {
    let data = sessions
        .data_dir()
        .ok_or(t!("데몬이 데이터 폴더를 모릅니다"))?
        .to_path_buf();
    let home = Home::from_env()?;
    let repo = sessions.knowledge_repo()?;
    let today = sessions.store().today()?;
    let _g = LOCK.lock().unwrap_or_else(|p| p.into_inner());
    personal::run(
        &Ctx {
            home: &home,
            data: &data,
            repo: repo.as_deref(),
            today: &today,
        },
        op,
    )
}
