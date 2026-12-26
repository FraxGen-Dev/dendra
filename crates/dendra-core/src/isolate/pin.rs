use std::path::Path;

#[cfg(windows)]
pub(super) struct Pins {
    pub(super) _files: [super::win::Held; 2],
}

#[cfg(not(windows))]
pub(super) enum Pins {}

#[cfg(windows)]
pub(super) fn pin(top: &Path, g: &super::GitDirs, fix: bool, stay: bool) -> Result<Pins, String> {
    use super::{Level, label, linked, win};
    if !fix {
        linked(top, g, false)?;
    }
    let hold = |dir: &Path, name: &str, text: &str| {
        let low = label(dir) != Some(Level::Medium) || (stay && win::can_relabel(dir).is_ok());
        win::put_held(dir, name, text.as_bytes(), low)
            .map(|h| if stay { h.keep_medium() } else { h })
            .map_err(|e| format!("{}: {e}", dir.join(name).display()))
    };
    let common = hold(
        &g.admin,
        "commondir",
        &format!("{}\n", super::COMMONDIR_TEXT),
    )?;
    let admin = g.admin.to_string_lossy().replace('\\', "/");
    let dot = hold(top, ".git", &format!("gitdir: {admin}\n"))?;
    linked(top, g, true)?;
    Ok(Pins {
        _files: [dot, common],
    })
}

#[cfg(not(windows))]
pub(super) fn pin(
    _top: &Path,
    _g: &super::GitDirs,
    _fix: bool,
    _stay: bool,
) -> Result<Pins, String> {
    Err(String::new())
}

#[cfg(windows)]
pub(super) fn for_turn(top: &Path) -> Result<Option<Pins>, String> {
    use super::{find, folded, medium_folder, own_path};
    match find(top)? {
        Some(e) => {
            let g = e
                .dirs
                .filter(|_| e.at == folded(&own_path(top)))
                .ok_or_else(|| super::moved(top, Some(&e.top)))?;
            pin(&e.top, &g, false, false).map(Some)
        }
        None if medium_folder(top) => Ok(None),
        None => Err(format!(
            "Low 프로세스가 쓸 수 있는 worktree인데 Dendra 기록이 없다: {}",
            top.display()
        )),
    }
}

#[cfg(not(windows))]
pub(super) fn for_turn(_top: &Path) -> Result<Option<Pins>, String> {
    Ok(None)
}
