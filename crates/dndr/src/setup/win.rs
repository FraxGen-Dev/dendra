use dendra_core::t;
use std::ffi::{OsStr, OsString, c_void};
use std::os::windows::ffi::{OsStrExt as _, OsStringExt as _};
use std::os::windows::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ,
    RRF_RT_REG_SZ, RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegGetValueW, RegSetValueExW,
};
use windows_sys::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Programs, FOLDERID_UserProgramFiles, KF_FLAG_CREATE,
    SHGetKnownFolderPath, ShellLink,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    IDYES, MB_DEFBUTTON2, MB_ICONINFORMATION, MB_ICONQUESTION, MB_OK, MB_SETFOREGROUND, MB_YESNO,
    MessageBoxW,
};
use windows_sys::core::{GUID, HRESULT};

use super::{Ask, DataQuestion, Layout, Report, UNINSTALL_KEY, shown};

fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

fn wstr(s: &str) -> Vec<u16> {
    wide(OsStr::new(s))
}

// ---------------------------------------------------------------------------------------------

fn known(id: &GUID) -> Result<PathBuf, String> {
    let mut p: *mut u16 = std::ptr::null_mut();
    let hr =
        unsafe { SHGetKnownFolderPath(id, KF_FLAG_CREATE as u32, std::ptr::null_mut(), &mut p) };
    if hr < 0 || p.is_null() {
        return Err(t!(
            "Windows 폴더 위치를 얻지 못했습니다(HRESULT {hr})",
            hr = format!("{hr:#010x}")
        ));
    }
    let path = unsafe {
        let mut n = 0;
        while *p.add(n) != 0 {
            n += 1;
        }
        let s = OsString::from_wide(std::slice::from_raw_parts(p, n));
        CoTaskMemFree(p as *const c_void);
        s
    };
    Ok(PathBuf::from(path))
}

impl Layout {
    pub fn system() -> Result<Layout, String> {
        #[cfg(debug_assertions)]
        if let Some(root) = std::env::var_os(super::ENV_TEST_ROOT).filter(|v| !v.is_empty()) {
            let reg = std::env::var(super::ENV_TEST_REG).unwrap_or_default();
            if !reg.starts_with(super::TEST_REG_PREFIX) || reg.len() == super::TEST_REG_PREFIX.len()
            {
                return Err(t!(
                    "{root}가 있으면 {reg_env}는 {prefix}…여야 합니다: {reg}",
                    root = super::ENV_TEST_ROOT,
                    reg_env = super::ENV_TEST_REG,
                    prefix = super::TEST_REG_PREFIX,
                    reg = format!("{reg:?}")
                ));
            }
            return Ok(Layout::under(Path::new(&root), &reg));
        }
        Ok(Layout {
            dir: known(&FOLDERID_UserProgramFiles)?.join("Dendra"),
            start_menu: known(&FOLDERID_Programs)?,
            desktop: known(&FOLDERID_Desktop)?,
            reg_key: UNINSTALL_KEY.into(),
        })
    }
}

// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Str(String),
    Dword(u32),
}

pub fn register(key: &str, values: &[(&str, Value)]) -> Result<(), String> {
    let mut h: HKEY = std::ptr::null_mut();
    let k = wstr(key);
    let r = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            k.as_ptr(),
            0,
            std::ptr::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            std::ptr::null(),
            &mut h,
            std::ptr::null_mut(),
        )
    };
    if r != ERROR_SUCCESS {
        return Err(t!(
            "레지스트리 키를 만들지 못했습니다: HKCU\\{key} (오류 {r})",
            key = key,
            r = r
        ));
    }
    let mut fail = None;
    for (name, v) in values {
        let n = wstr(name);
        let (kind, bytes): (u32, Vec<u8>) = match v {
            Value::Str(s) => (
                REG_SZ,
                wstr(s).iter().flat_map(|c| c.to_le_bytes()).collect(),
            ),
            Value::Dword(d) => (REG_DWORD, d.to_le_bytes().to_vec()),
        };
        let r =
            unsafe { RegSetValueExW(h, n.as_ptr(), 0, kind, bytes.as_ptr(), bytes.len() as u32) };
        if r != ERROR_SUCCESS {
            fail = Some(t!(
                "레지스트리 값을 쓰지 못했습니다: {name} (오류 {r})",
                name = name,
                r = r
            ));
            break;
        }
    }
    unsafe { RegCloseKey(h) };
    fail.map_or(Ok(()), Err)
}

pub fn unregister(key: &str) -> Result<(), String> {
    let k = wstr(key);
    let r = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, k.as_ptr()) };
    if r == ERROR_SUCCESS || r == ERROR_FILE_NOT_FOUND {
        Ok(())
    } else {
        Err(t!(
            "레지스트리 키를 지우지 못했습니다: HKCU\\{key} (오류 {r})",
            key = key,
            r = r
        ))
    }
}

pub fn read_string(key: &str, name: &str) -> Option<String> {
    let (k, n) = (wstr(key), wstr(name));
    let mut buf = vec![0u16; 2048];
    let mut len = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            k.as_ptr(),
            n.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr() as *mut c_void,
            &mut len,
        )
    };
    if r != ERROR_SUCCESS {
        return None;
    }
    let chars = (len as usize / 2).saturating_sub(1);
    Some(String::from_utf16_lossy(&buf[..chars]))
}

// ---------------------------------------------------------------------------------------------

const IID_ISHELLLINKW: GUID = GUID::from_u128(0x000214f9_0000_0000_c000_000000000046);
const IID_IPERSISTFILE: GUID = GUID::from_u128(0x0000010b_0000_0000_c000_000000000046);

type Fn0 = unsafe extern "system" fn(*mut c_void) -> u32;
type FnQi = unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT;
type FnStr = unsafe extern "system" fn(*mut c_void, *const u16) -> HRESULT;
type FnIcon = unsafe extern "system" fn(*mut c_void, *const u16, i32) -> HRESULT;
type FnGetPath = unsafe extern "system" fn(*mut c_void, *mut u16, i32, *mut c_void, u32) -> HRESULT;
type FnSave = unsafe extern "system" fn(*mut c_void, *const u16, i32) -> HRESULT;
type FnLoad = unsafe extern "system" fn(*mut c_void, *const u16, u32) -> HRESULT;
type Slot = *const c_void;

#[repr(C)]
struct ShellLinkVtbl {
    query_interface: FnQi,
    add_ref: Fn0,
    release: Fn0,
    get_path: FnGetPath,
    get_id_list: Slot,
    set_id_list: Slot,
    get_description: Slot,
    set_description: FnStr,
    get_working_directory: Slot,
    set_working_directory: FnStr,
    get_arguments: Slot,
    set_arguments: FnStr,
    get_hotkey: Slot,
    set_hotkey: Slot,
    get_show_cmd: Slot,
    set_show_cmd: Slot,
    get_icon_location: Slot,
    set_icon_location: FnIcon,
    set_relative_path: Slot,
    resolve: Slot,
    set_path: FnStr,
}

#[repr(C)]
struct PersistFileVtbl {
    query_interface: FnQi,
    add_ref: Fn0,
    release: Fn0,
    get_class_id: Slot,
    is_dirty: Slot,
    load: FnLoad,
    save: FnSave,
    save_completed: Slot,
    get_cur_file: Slot,
}

struct Com<V> {
    ptr: *mut c_void,
    _v: std::marker::PhantomData<V>,
}

impl<V> Com<V> {
    fn vtbl(&self) -> &V {
        unsafe { &**(self.ptr as *const *const V) }
    }
}

impl<V> Drop for Com<V> {
    fn drop(&mut self) {
        unsafe {
            let tbl = *(self.ptr as *const *const [Slot; 3]);
            let release: Fn0 = std::mem::transmute((*tbl)[2]);
            release(self.ptr);
        }
    }
}

fn check(hr: HRESULT, what: &str) -> Result<(), String> {
    if hr < 0 {
        Err(t!(
            "{what}에 실패했습니다(HRESULT {hr})",
            what = what,
            hr = format!("{hr:#010x}")
        ))
    } else {
        Ok(())
    }
}

fn com_init() {
    unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) };
}

fn shell_link() -> Result<(Com<ShellLinkVtbl>, Com<PersistFileVtbl>), String> {
    com_init();
    let mut p: *mut c_void = std::ptr::null_mut();
    let hr = unsafe {
        CoCreateInstance(
            &ShellLink,
            std::ptr::null_mut(),
            CLSCTX_INPROC_SERVER,
            &IID_ISHELLLINKW,
            &mut p,
        )
    };
    check(hr, t!("바로가기 만들기(CoCreateInstance)"))?;
    let link = Com::<ShellLinkVtbl> {
        ptr: p,
        _v: std::marker::PhantomData,
    };
    let mut q: *mut c_void = std::ptr::null_mut();
    let hr = unsafe { (link.vtbl().query_interface)(link.ptr, &IID_IPERSISTFILE, &mut q) };
    check(hr, t!("바로가기 저장 준비(IPersistFile)"))?;
    let file = Com::<PersistFileVtbl> {
        ptr: q,
        _v: std::marker::PhantomData,
    };
    Ok((link, file))
}

pub fn make_link(link: &Path, target: &Path, description: &str) -> Result<(), String> {
    let (sl, pf) = shell_link()?;
    let t = wide(target.as_os_str());
    let dir = wide(target.parent().unwrap_or(target).as_os_str());
    let desc = wstr(description);
    let empty = wstr("");
    let out = wide(link.as_os_str());
    let v = sl.vtbl();
    unsafe {
        check((v.set_path)(sl.ptr, t.as_ptr()), t!("바로가기 대상 정하기"))?;
        check(
            (v.set_arguments)(sl.ptr, empty.as_ptr()),
            t!("바로가기 인자 정하기"),
        )?;
        check(
            (v.set_working_directory)(sl.ptr, dir.as_ptr()),
            t!("바로가기 작업 폴더 정하기"),
        )?;
        check(
            (v.set_description)(sl.ptr, desc.as_ptr()),
            t!("바로가기 설명 정하기"),
        )?;
        check(
            (v.set_icon_location)(sl.ptr, t.as_ptr(), 0),
            t!("바로가기 아이콘 정하기"),
        )?;
        check(
            (pf.vtbl().save)(pf.ptr, out.as_ptr(), 1),
            &t!("바로가기 저장({path})", path = shown(link)),
        )?;
    }
    Ok(())
}

pub fn link_target(link: &Path) -> Result<PathBuf, String> {
    let (sl, pf) = shell_link()?;
    let l = wide(link.as_os_str());
    let mut buf = vec![0u16; 1024];
    unsafe {
        check((pf.vtbl().load)(pf.ptr, l.as_ptr(), 0), t!("바로가기 읽기"))?;
        check(
            (sl.vtbl().get_path)(
                sl.ptr,
                buf.as_mut_ptr(),
                buf.len() as i32,
                std::ptr::null_mut(),
                0,
            ),
            t!("바로가기 대상 읽기"),
        )?;
    }
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Ok(PathBuf::from(OsString::from_wide(&buf[..n])))
}

// ---------------------------------------------------------------------------------------------

fn title() -> &'static str {
    t!("Dendra 제거")
}

fn message(text: &str, style: u32) -> i32 {
    let (t, c) = (wstr(text), wstr(title()));
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            t.as_ptr(),
            c.as_ptr(),
            style | MB_SETFOREGROUND,
        )
    }
}

pub fn proceed_text(layout: &Layout) -> String {
    t!(
        "Dendra를 이 PC에서 제거할까요?\n\n\
         바로가기, 앱 목록의 항목, 프로그램 파일을 지웁니다.\n{dir}\n\n\
         지식 저장소는 지우지 않습니다.",
        dir = shown(&layout.dir)
    )
}

pub fn data_text(q: &DataQuestion) -> String {
    let mut s = t!(
        "데이터 폴더에서 Dendra가 만든 것도 지울까요?\n\n{dir}\n\n\
         작업 대장(DB), 대화 기록 사본, 기록 파일, 카드별 작업 폴더를 지웁니다. 지우면 되돌릴 수 없습니다.\n\
         그 밖의 파일과 git 저장소는 남깁니다. 커밋하지 않은 변경이 있는 작업 폴더도 남깁니다.\n\
         다시 설치해 이어 쓰려면 남겨 두십시오.\n\n",
        dir = shown(&q.dir)
    );
    if let Some(d) = &q.not_default {
        s.push_str(&t!(
            "이 폴더는 기본 자리({dir})가 아닙니다. 따로 정한 폴더입니다.\n\n",
            dir = shown(d)
        ));
    }
    match &q.knowledge {
        Some(k) => s.push_str(&t!(
            "지식 저장소는 어느 쪽을 골라도 남습니다:\n{path}\n\n",
            path = shown(k)
        )),
        None => s.push_str(t!("지식 저장소는 어느 쪽을 골라도 남습니다.\n\n")),
    }
    s.push_str(t!("[예] 지웁니다    [아니요] 남깁니다(권장)"));
    s
}

pub struct Boxes<'a> {
    pub layout: &'a Layout,
}

impl Ask for Boxes<'_> {
    fn proceed(&self) -> bool {
        message(&proceed_text(self.layout), MB_YESNO | MB_ICONQUESTION) == IDYES
    }

    fn remove_data(&self, q: &DataQuestion) -> bool {
        message(&data_text(q), MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2) == IDYES
    }

    fn done(&self, report: &Report) {
        message(&report.text(), MB_OK | MB_ICONINFORMATION);
    }
}

// ---------------------------------------------------------------------------------------------

pub const ENV_RM: &str = "DENDRA_RM";
pub const ENV_REG: &str = "DENDRA_REG";

pub fn delete_script() -> String {
    let files: Vec<String> = super::FILES
        .iter()
        .map(|f| format!("\"!{ENV_RM}!\\{f}\""))
        .collect();
    format!(
        "/d /q /v:on /s /c \"for /l %i in (1,1,60) do @(\
         \"!SystemRoot!\\System32\\PING.EXE\" -n 2 127.0.0.1 >nul & \
         del /f /q {} 2>nul & \
         if not exist \"!{ENV_RM}!\\dndr.exe\" if not exist \"!{ENV_RM}!\\dendra.exe\" \
         (rmdir \"!{ENV_RM}!\" 2>nul & \
         \"!SystemRoot!\\System32\\reg.exe\" delete \"!{ENV_REG}!\" /f >nul 2>nul & exit 0))\"",
        files.join(" ")
    )
}

pub fn delete_later(dir: &Path, reg_key: &str) -> Result<u32, String> {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    let root = std::env::var_os("SystemRoot")
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "C:\\Windows".into());
    let exe = PathBuf::from(&root).join("System32").join("cmd.exe");
    let child = Command::new(&exe)
        .raw_arg(delete_script())
        .env(ENV_RM, shown(dir))
        .env(ENV_REG, format!("HKCU\\{reg_key}"))
        .env("SystemRoot", &root)
        .current_dir(std::env::temp_dir())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP)
        .spawn()
        .map_err(|e| t!("프로그램 파일을 지울 준비를 하지 못했습니다: {e}", e = e))?;
    Ok(child.id())
}

// ---------------------------------------------------------------------------------------------

pub fn others_running(dir: &Path) -> Vec<(u32, String)> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };
    let Ok(table) = dendra_core::proc::process_table() else {
        return Vec::new();
    };
    let Ok(dir) = std::fs::canonicalize(dir) else {
        return Vec::new();
    };
    let mut mine = vec![std::process::id()];
    while mine.len() < 64 {
        let last = *mine.last().unwrap_or(&0);
        match table.iter().find(|e| e.pid == last) {
            Some(e) if e.parent_pid != 0 && !mine.contains(&e.parent_pid) => {
                mine.push(e.parent_pid)
            }
            _ => break,
        }
    }
    let mut found = Vec::new();
    for e in &table {
        if mine.contains(&e.pid)
            || !super::FILES[..2]
                .iter()
                .any(|f| e.exe.eq_ignore_ascii_case(f))
        {
            continue;
        }
        let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, e.pid) };
        if h.is_null() {
            continue;
        }
        let mut buf = vec![0u16; 32 * 1024];
        let mut n = buf.len() as u32;
        let ok = unsafe { QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut n) };
        unsafe { CloseHandle(h) };
        if ok == 0 {
            continue;
        }
        let image = PathBuf::from(OsString::from_wide(&buf[..n as usize]));
        let here = image
            .parent()
            .and_then(|p| std::fs::canonicalize(p).ok())
            .is_some_and(|p| p == dir);
        if here {
            found.push((e.pid, e.exe.clone()));
        }
    }
    found
}
