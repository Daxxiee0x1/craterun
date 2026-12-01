#![allow(unsafe_code)]

use std::ffi::{c_void, OsStr};
use std::fs::{self, OpenOptions};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::ptr::{null, null_mut};

use craterun_core::CrateRunError;
use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};

const TOKEN_QUERY: u32 = 0x0008;
const TOKEN_USER_CLASS: u32 = 1;
const SDDL_REVISION_1: u32 = 1;
const SE_FILE_OBJECT: u32 = 1;
const DACL_SECURITY_INFORMATION: u32 = 0x0000_0004;
const PROTECTED_DACL_SECURITY_INFORMATION: u32 = 0x8000_0000;
const FILE_READ_ATTRIBUTES: u32 = 0x0080;
const FILE_SHARE_ALL: u32 = 0x0000_0001 | 0x0000_0002 | 0x0000_0004;
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;
const PROCESS_SET_QUOTA: u32 = 0x0100;
const PROCESS_TERMINATE: u32 = 0x0001;
const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS: u32 = 9;
const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;

#[repr(C)]
#[allow(dead_code)]
struct SidAndAttributes {
    sid: *mut c_void,
    attributes: u32,
}

#[repr(C)]
struct TokenUser {
    user: SidAndAttributes,
}

#[repr(C)]
#[allow(dead_code)]
struct SecurityAttributes {
    n_length: u32,
    lp_security_descriptor: *mut c_void,
    b_inherit_handle: i32,
}

#[repr(C)]
#[derive(Default)]
#[allow(dead_code)]
struct FileTime {
    dw_low_date_time: u32,
    dw_high_date_time: u32,
}

#[repr(C)]
#[derive(Default)]
#[allow(dead_code)]
struct ByHandleFileInformation {
    dw_file_attributes: u32,
    ft_creation_time: FileTime,
    ft_last_access_time: FileTime,
    ft_last_write_time: FileTime,
    dw_volume_serial_number: u32,
    n_file_size_high: u32,
    n_file_size_low: u32,
    n_number_of_links: u32,
    n_file_index_high: u32,
    n_file_index_low: u32,
}

#[repr(C)]
#[derive(Default)]
#[allow(dead_code)]
struct JobObjectBasicLimitInformation {
    per_process_user_time_limit: i64,
    per_job_user_time_limit: i64,
    limit_flags: u32,
    minimum_working_set_size: usize,
    maximum_working_set_size: usize,
    active_process_limit: u32,
    affinity: usize,
    priority_class: u32,
    scheduling_class: u32,
}

#[repr(C)]
#[derive(Default)]
#[allow(dead_code)]
struct IoCounters {
    read_operation_count: u64,
    write_operation_count: u64,
    other_operation_count: u64,
    read_transfer_count: u64,
    write_transfer_count: u64,
    other_transfer_count: u64,
}

#[repr(C)]
#[derive(Default)]
#[allow(dead_code)]
struct JobObjectExtendedLimitInformation {
    basic_limit_information: JobObjectBasicLimitInformation,
    io_info: IoCounters,
    process_memory_limit: usize,
    job_memory_limit: usize,
    peak_process_memory_used: usize,
    peak_job_memory_used: usize,
}

#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentProcess() -> *mut c_void;
    fn CloseHandle(h_object: *mut c_void) -> i32;
    fn LocalFree(h_mem: *mut c_void) -> *mut c_void;
    fn GetLastError() -> u32;
    fn GetFileInformationByHandle(
        h_file: *mut c_void,
        lp_file_information: *mut ByHandleFileInformation,
    ) -> i32;
    fn CreateJobObjectW(lp_job_attributes: *const c_void, lp_name: *const u16) -> *mut c_void;
    fn SetInformationJobObject(
        h_job: *mut c_void,
        job_object_information_class: u32,
        lp_job_object_information: *const c_void,
        cb_job_object_information_length: u32,
    ) -> i32;
    fn OpenProcess(
        dw_desired_access: u32,
        b_inherit_handle: i32,
        dw_process_id: u32,
    ) -> *mut c_void;
    fn AssignProcessToJobObject(h_job: *mut c_void, h_process: *mut c_void) -> i32;
    fn TerminateJobObject(h_job: *mut c_void, u_exit_code: u32) -> i32;
}

#[link(name = "advapi32")]
extern "system" {
    fn OpenProcessToken(
        process_handle: *mut c_void,
        desired_access: u32,
        token_handle: *mut *mut c_void,
    ) -> i32;
    fn GetTokenInformation(
        token_handle: *mut c_void,
        token_information_class: u32,
        token_information: *mut c_void,
        token_information_length: u32,
        return_length: *mut u32,
    ) -> i32;
    fn ConvertSidToStringSidW(sid: *mut c_void, string_sid: *mut *mut u16) -> i32;
    fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
        string_security_descriptor: *const u16,
        string_sd_revision: u32,
        security_descriptor: *mut *mut c_void,
        security_descriptor_size: *mut u32,
    ) -> i32;
    fn GetSecurityDescriptorDacl(
        p_security_descriptor: *mut c_void,
        lpb_dacl_present: *mut i32,
        p_dacl: *mut *mut c_void,
        lpb_dacl_defaulted: *mut i32,
    ) -> i32;
    fn SetNamedSecurityInfoW(
        p_object_name: *mut u16,
        object_type: u32,
        security_information: u32,
        psid_owner: *mut c_void,
        psid_group: *mut c_void,
        p_dacl: *mut c_void,
        p_sacl: *mut c_void,
    ) -> u32;
}

struct HandleGuard(*mut c_void);

impl Drop for HandleGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: handle kernel dimiliki penuh oleh HandleGuard dan ditutup tepat sekali.
            let _ = unsafe { CloseHandle(self.0) };
            self.0 = null_mut();
        }
    }
}

struct LocalFreeGuard(*mut c_void);

impl Drop for LocalFreeGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: pointer dialokasikan Win32 LocalAlloc (SDDL/SID) dan dibebaskan sekali.
            let _ = unsafe { LocalFree(self.0) };
            self.0 = null_mut();
        }
    }
}

fn last_err(op: &str) -> CrateRunError {
    // SAFETY: GetLastError aman dipanggil kapan saja dari thread saat ini.
    let code = unsafe { GetLastError() };
    CrateRunError::Internal(format!("{op} gagal (kode {code})"))
}

fn wide_null(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

pub fn current_user_sid() -> Result<String, CrateRunError> {
    let mut token: *mut c_void = null_mut();
    // SAFETY: GetCurrentProcess mengembalikan pseudo-handle sah; token ditutup oleh HandleGuard.
    let opened = unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) };
    if opened == 0 || token.is_null() {
        return Err(last_err("OpenProcessToken"));
    }
    let _token_guard = HandleGuard(token);

    let mut needed: u32 = 0;
    // SAFETY: panggilan pertama dengan buffer null meminta ukuran buffer TokenUser.
    let _ = unsafe { GetTokenInformation(token, TOKEN_USER_CLASS, null_mut(), 0, &mut needed) };
    if needed == 0 {
        return Err(last_err("GetTokenInformation(size)"));
    }

    let words = (needed as usize).div_ceil(std::mem::size_of::<usize>());
    let mut buf = vec![0usize; words];
    // SAFETY: buf ter-align ke usize dengan kapasitas >= needed byte.
    let ok = unsafe {
        GetTokenInformation(
            token,
            TOKEN_USER_CLASS,
            buf.as_mut_ptr().cast::<c_void>(),
            needed,
            &mut needed,
        )
    };
    if ok == 0 {
        return Err(last_err("GetTokenInformation"));
    }

    // SAFETY: buf berisi struct TOKEN_USER yang diinisialisasi kernel Windows.
    let sid_ptr_raw = unsafe { (*buf.as_ptr().cast::<TokenUser>()).user.sid };
    if sid_ptr_raw.is_null() {
        return Err(CrateRunError::Internal(
            "SID pengguna Windows kosong".into(),
        ));
    }

    let mut sid_wide: *mut u16 = null_mut();
    // SAFETY: sid_ptr_raw sah selama buf hidup; sid_wide dibebaskan oleh LocalFreeGuard.
    let conv = unsafe { ConvertSidToStringSidW(sid_ptr_raw, &mut sid_wide) };
    if conv == 0 || sid_wide.is_null() {
        return Err(last_err("ConvertSidToStringSidW"));
    }
    let _sid_guard = LocalFreeGuard(sid_wide.cast::<c_void>());

    // SAFETY: sid_wide adalah string UTF-16 null-terminated hasil ConvertSidToStringSidW.
    let sid = unsafe {
        let mut len = 0usize;
        while *sid_wide.add(len) != 0 {
            len += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(sid_wide, len))
    };
    if !sid.starts_with("S-1-") {
        return Err(CrateRunError::Internal(format!(
            "format SID Windows tidak dikenali: {sid}"
        )));
    }
    Ok(sid)
}

fn build_security_descriptor(sddl: &str) -> Result<LocalFreeGuard, CrateRunError> {
    let sddl_w = wide_null(OsStr::new(sddl));
    let mut sd: *mut c_void = null_mut();
    // SAFETY: sddl_w UTF-16 null-terminated valid; sd dibebaskan oleh LocalFreeGuard.
    let ok = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl_w.as_ptr(),
            SDDL_REVISION_1,
            &mut sd,
            null_mut(),
        )
    };
    if ok == 0 || sd.is_null() {
        return Err(last_err(
            "ConvertStringSecurityDescriptorToSecurityDescriptorW",
        ));
    }
    Ok(LocalFreeGuard(sd))
}

pub fn set_owner_only_dacl(path: &Path, is_dir: bool) -> Result<(), CrateRunError> {
    let sid = current_user_sid()?;
    let sddl = if is_dir {
        format!("D:P(A;OICI;GA;;;{sid})")
    } else {
        format!("D:P(A;;GA;;;{sid})")
    };
    let sd_guard = build_security_descriptor(&sddl)?;

    let mut dacl_present: i32 = 0;
    let mut dacl: *mut c_void = null_mut();
    let mut dacl_defaulted: i32 = 0;
    // SAFETY: sd_guard.0 adalah security descriptor sah dari SDDL.
    let got = unsafe {
        GetSecurityDescriptorDacl(
            sd_guard.0,
            &mut dacl_present,
            &mut dacl,
            &mut dacl_defaulted,
        )
    };
    if got == 0 || dacl_present == 0 || dacl.is_null() {
        return Err(last_err("GetSecurityDescriptorDacl"));
    }

    let mut path_w = wide_null(path.as_os_str());
    // SAFETY: path_w null-terminated dan dacl tetap hidup selama sd_guard masih hidup.
    let status = unsafe {
        SetNamedSecurityInfoW(
            path_w.as_mut_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            dacl,
            null_mut(),
        )
    };
    if status != 0 {
        return Err(CrateRunError::Internal(format!(
            "gagal menerapkan ACL khusus pemilik pada {} (kode {status})",
            path.display()
        )));
    }
    Ok(())
}

pub fn create_owner_only_named_pipe(
    pipe_path: &Path,
    first_instance: bool,
) -> Result<NamedPipeServer, CrateRunError> {
    let sid = current_user_sid()?;
    let sddl = format!("D:P(A;;GA;;;{sid})");
    let sd_guard = build_security_descriptor(&sddl)?;

    let mut sa = SecurityAttributes {
        n_length: std::mem::size_of::<SecurityAttributes>() as u32,
        lp_security_descriptor: sd_guard.0,
        b_inherit_handle: 0,
    };
    let mut opts = ServerOptions::new();
    opts.first_pipe_instance(first_instance)
        .reject_remote_clients(true);

    // SAFETY: sa dan sd_guard.0 valid selama create_with_security_attributes_raw berjalan.
    unsafe {
        opts.create_with_security_attributes_raw(
            pipe_path,
            (&mut sa as *mut SecurityAttributes).cast::<c_void>(),
        )
    }
    .map_err(|e| {
        CrateRunError::Internal(format!(
            "gagal membuat named pipe {}: {e}",
            pipe_path.display()
        ))
    })
}

pub fn reject_hardlink_path(path: &Path) -> Result<(), CrateRunError> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink()
                || (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
            {
                return Err(CrateRunError::PathOutsideProject(
                    "reparse point/symlink ditolak pada target berkas (S-10)".into(),
                ));
            }
            if meta.is_dir() {
                return Ok(());
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(CrateRunError::Internal(e.to_string())),
    }

    let file = OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_ALL)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .map_err(|e| CrateRunError::Internal(format!("gagal buka handle metadata berkas: {e}")))?;

    let mut info = ByHandleFileInformation::default();
    // SAFETY: handle berkas sah selama pemanggilan dan struct info terinisialisasi valid.
    let ok = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) };
    if ok == 0 {
        return Err(last_err("GetFileInformationByHandle"));
    }
    if (info.dw_file_attributes & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
        return Err(CrateRunError::PathOutsideProject(
            "reparse point ditolak pada handle berkas (S-10)".into(),
        ));
    }
    if info.n_number_of_links > 1 {
        return Err(CrateRunError::PathOutsideProject(
            "tulis pada berkas hardlink (nlink > 1) ditolak (S-10)".into(),
        ));
    }
    Ok(())
}

pub struct WindowsJobObject {
    handle: *mut c_void,
}

// SAFETY: Handle Windows Job Object thread-safe untuk TerminateJobObject dan ditutup sekali saat Drop.
unsafe impl Send for WindowsJobObject {}
unsafe impl Sync for WindowsJobObject {}

impl WindowsJobObject {
    pub fn attach_pid(pid: u32) -> Result<Self, CrateRunError> {
        // SAFETY: CreateJobObjectW dengan null membuat job object anonim baru.
        let job = unsafe { CreateJobObjectW(null(), null()) };
        if job.is_null() {
            return Err(last_err("CreateJobObjectW"));
        }
        let guard = Self { handle: job };

        let mut info = JobObjectExtendedLimitInformation::default();
        info.basic_limit_information.limit_flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: guard.handle sah dan ukuran struct cocok dengan kelas informasi 9.
        let set_ok = unsafe {
            SetInformationJobObject(
                guard.handle,
                JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS,
                (&info as *const JobObjectExtendedLimitInformation).cast::<c_void>(),
                std::mem::size_of::<JobObjectExtendedLimitInformation>() as u32,
            )
        };
        if set_ok == 0 {
            return Err(last_err("SetInformationJobObject"));
        }

        // SAFETY: membuka handle proses anak untuk penugasan ke job object.
        let proc_handle = unsafe { OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, 0, pid) };
        if proc_handle.is_null() {
            return Err(last_err(&format!("OpenProcess(pid={pid})")));
        }
        let _proc_guard = HandleGuard(proc_handle);

        // SAFETY: guard.handle dan proc_handle keduanya handle kernel sah.
        let assign_ok = unsafe { AssignProcessToJobObject(guard.handle, proc_handle) };
        if assign_ok == 0 {
            return Err(last_err("AssignProcessToJobObject"));
        }
        Ok(guard)
    }

    pub fn terminate(&self) {
        if !self.handle.is_null() {
            // SAFETY: self.handle sah selama &self hidup; TerminateJobObject thread-safe.
            let _ = unsafe { TerminateJobObject(self.handle, 1) };
        }
    }
}

impl Drop for WindowsJobObject {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            // SAFETY: menutup handle job object sekali; KILL_ON_JOB_CLOSE mematikan seluruh pohon anak.
            let _ = unsafe { CloseHandle(self.handle) };
            self.handle = null_mut();
        }
    }
}
