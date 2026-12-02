use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_BROKEN_PIPE, FALSE, GetLastError, HANDLE, HWND, WAIT_OBJECT_0,
};
use windows_sys::Win32::Storage::FileSystem::{ReadFile, WriteFile};
use windows_sys::Win32::System::Console::{
    COORD, ClosePseudoConsole, CreatePseudoConsole, HPCON, ResizePseudoConsole,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::Threading::{
    CREATE_SUSPENDED, CreateProcessW, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT,
    GetExitCodeProcess, INFINITE, InitializeProcThreadAttributeList,
    LPPROC_THREAD_ATTRIBUTE_LIST, PROCESS_INFORMATION, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE,
    ResumeThread, STARTUPINFOEXW, STARTUPINFOW, UpdateProcThreadAttribute, WaitForSingleObject,
};
use windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::logger;
use crate::terminal::TerminalBuffer;

pub const WM_APP_SCRIPT_EXITED: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 10;

pub struct ConPtySession {
    h_pc: HPCON,
    h_job: HANDLE,
    pipe_in: Arc<Mutex<HANDLE>>,
    h_pipe_out: HANDLE,
    paused: Arc<(Mutex<bool>, Condvar)>,
    stopping: Arc<AtomicBool>,
    pending_draw: Arc<AtomicBool>,
    reader_thread: Option<JoinHandle<()>>,
    waiter_thread: Option<JoinHandle<()>>,
}

fn bom_free_copy(bat_path: &Path) -> std::path::PathBuf {
    let Ok(bytes) = std::fs::read(bat_path) else {
        return bat_path.to_path_buf();
    };
    let Some(body) = bytes.strip_prefix(b"\xEF\xBB\xBF") else {
        return bat_path.to_path_buf();
    };
    let dir = logger::app_data_dir().join("run");
    let dest = dir.join(bat_path.file_name().unwrap_or_default());
    if std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&dest, body)).is_ok() {
        dest
    } else {
        bat_path.to_path_buf()
    }
}

impl ConPtySession {
    pub fn spawn(
        bat_path: &Path,
        cols: u16,
        rows: u16,
        buffer: Arc<Mutex<TerminalBuffer>>,
        notify_hwnd: HWND,
    ) -> Result<Self, String> {
        let cols = cols.max(20) as i16;
        let rows = rows.max(10) as i16;

        let mut pty_in_read: HANDLE = 0;
        let mut pty_in_write: HANDLE = 0;
        let mut pty_out_read: HANDLE = 0;
        let mut pty_out_write: HANDLE = 0;

        let (h_pc, h_job, h_proc) = unsafe {
            if CreatePipe(&mut pty_in_read, &mut pty_in_write, null(), 0) == FALSE {
                return Err(format!("CreatePipe(in) failed: {}", GetLastError()));
            }
            if CreatePipe(&mut pty_out_read, &mut pty_out_write, null(), 0) == FALSE {
                CloseHandle(pty_in_read);
                CloseHandle(pty_in_write);
                return Err(format!("CreatePipe(out) failed: {}", GetLastError()));
            }

            let size = COORD { X: cols, Y: rows };
            let mut h_pc: HPCON = 0;
            let hr = CreatePseudoConsole(size, pty_in_read, pty_out_write, 0, &mut h_pc);
            // ConPTY duplicates the handles internally, so close our child ends now.
            CloseHandle(pty_in_read);
            CloseHandle(pty_out_write);

            if hr < 0 || h_pc == 0 {
                CloseHandle(pty_in_write);
                CloseHandle(pty_out_read);
                return Err(format!("CreatePseudoConsole failed: HRESULT 0x{:08X}", hr as u32));
            }

            let h_job = CreateJobObjectW(null(), null());
            if h_job == 0 {
                let err = GetLastError();
                ClosePseudoConsole(h_pc);
                CloseHandle(pty_in_write);
                CloseHandle(pty_out_read);
                return Err(format!("CreateJobObjectW failed: {}", err));
            }

            let mut job_info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = zeroed();
            job_info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            if SetInformationJobObject(
                h_job,
                JobObjectExtendedLimitInformation,
                (&job_info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast::<c_void>(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            ) == FALSE
            {
                let err = GetLastError();
                CloseHandle(h_job);
                ClosePseudoConsole(h_pc);
                CloseHandle(pty_in_write);
                CloseHandle(pty_out_read);
                return Err(format!("SetInformationJobObject failed: {}", err));
            }

            let mut attr_size: usize = 0;
            InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut attr_size);
            let mut attr_buf = vec![0usize; (attr_size + size_of::<usize>() - 1) / size_of::<usize>()];
            let attr_list = attr_buf.as_mut_ptr() as LPPROC_THREAD_ATTRIBUTE_LIST;

            if InitializeProcThreadAttributeList(attr_list, 1, 0, &mut attr_size) == FALSE {
                let err = GetLastError();
                CloseHandle(h_job);
                ClosePseudoConsole(h_pc);
                CloseHandle(pty_in_write);
                CloseHandle(pty_out_read);
                return Err(format!("InitializeProcThreadAttributeList failed: {}", err));
            }

            if UpdateProcThreadAttribute(
                attr_list,
                0,
                PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
                h_pc as *const c_void,
                size_of::<HPCON>(),
                null_mut(),
                null_mut(),
            ) == FALSE
            {
                let err = GetLastError();
                DeleteProcThreadAttributeList(attr_list);
                CloseHandle(h_job);
                ClosePseudoConsole(h_pc);
                CloseHandle(pty_in_write);
                CloseHandle(pty_out_read);
                return Err(format!("UpdateProcThreadAttribute failed: {}", err));
            }

            let mut si_ex: STARTUPINFOEXW = zeroed();
            si_ex.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
            si_ex.lpAttributeList = attr_list;

            let run_path = bom_free_copy(bat_path);
            let cmd_line = format!("cmd.exe /d /q /c \"call \"{}\"\"", run_path.display());
            let mut cmd_wide: Vec<u16> = cmd_line.encode_utf16().chain(std::iter::once(0)).collect();

            let work_dir_wide: Option<Vec<u16>> = bat_path
                .parent()
                .map(|p| p.as_os_str().to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect());
            let work_dir_ptr = work_dir_wide.as_ref().map_or(null(), |v| v.as_ptr());

            let mut pi: PROCESS_INFORMATION = zeroed();
            let created = CreateProcessW(
                null(),
                cmd_wide.as_mut_ptr(),
                null(),
                null(),
                FALSE,
                EXTENDED_STARTUPINFO_PRESENT | CREATE_SUSPENDED,
                null(),
                work_dir_ptr,
                &si_ex.StartupInfo as *const STARTUPINFOW,
                &mut pi,
            );

            DeleteProcThreadAttributeList(attr_list);

            if created == FALSE {
                let err = GetLastError();
                CloseHandle(h_job);
                ClosePseudoConsole(h_pc);
                CloseHandle(pty_in_write);
                CloseHandle(pty_out_read);
                return Err(format!("CreateProcessW failed: {}", err));
            }

            if AssignProcessToJobObject(h_job, pi.hProcess) == FALSE {
                let err = GetLastError();
                logger::warn(&format!("AssignProcessToJobObject failed: {}", err));
            }

            ResumeThread(pi.hThread);
            CloseHandle(pi.hThread);

            (h_pc, h_job, pi.hProcess)
        };

            let pipe_in = Arc::new(Mutex::new(pty_in_write));
            let paused = Arc::new((Mutex::new(false), Condvar::new()));
            let stopping = Arc::new(AtomicBool::new(false));
            let pending_draw = Arc::new(AtomicBool::new(false));

            let reader_thread = {
                let pipe_in_ref = Arc::clone(&pipe_in);
                let paused_ref = Arc::clone(&paused);
                let stopping_ref = Arc::clone(&stopping);
                let pending_ref = Arc::clone(&pending_draw);
                let buffer_ref = Arc::clone(&buffer);
                let pipe_out = pty_out_read;
                thread::spawn(move || {
                    let mut chunk = vec![0u8; 65536];
                    loop {
                        {
                            let mut guard = paused_ref.0.lock().unwrap();
                            while *guard && !stopping_ref.load(Ordering::Acquire) {
                                guard = paused_ref.1.wait(guard).unwrap();
                            }
                        }
                        if stopping_ref.load(Ordering::Acquire) {
                            break;
                        }

                        let mut bytes_read: u32 = 0;
                        let ok = unsafe {
                            ReadFile(
                                pipe_out,
                                chunk.as_mut_ptr(),
                                chunk.len() as u32,
                                &mut bytes_read,
                                null_mut(),
                            )
                        };
                        if ok == FALSE || bytes_read == 0 {
                            let err = unsafe { GetLastError() };
                            if err != ERROR_BROKEN_PIPE && !stopping_ref.load(Ordering::Acquire) {
                                logger::warn(&format!("ConPTY ReadFile ended: err={}", err));
                            }
                            break;
                        }

                        let (replies, ready) = {
                            let mut buf = buffer_ref.lock().unwrap();
                            let r = buf.feed(&chunk[..bytes_read as usize]);
                            (r, buf.is_ready_to_present())
                        };
                        if ready {
                            pending_ref.store(true, Ordering::Release);
                        }

                        if !replies.is_empty() {
                            if let Ok(in_guard) = pipe_in_ref.lock() {
                                if *in_guard != 0 {
                                    let mut written: u32 = 0;
                                    unsafe {
                                        WriteFile(
                                            *in_guard,
                                            replies.as_ptr(),
                                            replies.len() as u32,
                                            &mut written,
                                            null_mut(),
                                        );
                                    }
                                }
                            }
                        }
                    }
                })
            };

            let waiter_thread = {
                let stopping_ref = Arc::clone(&stopping);
                let buffer_ref = Arc::clone(&buffer);
                let script_name = bat_path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "script.bat".to_string());
                thread::spawn(move || {
                    let mut exit_code: u32 = 0;
                    unsafe {
                        let wait = WaitForSingleObject(h_proc, INFINITE);
                        if wait == WAIT_OBJECT_0 {
                            GetExitCodeProcess(h_proc, &mut exit_code);
                        }
                        CloseHandle(h_proc);
                    }

                    if !stopping_ref.load(Ordering::Acquire) {
                        if exit_code == 0 {
                            logger::info(&format!("Script '{}' exited with code 0", script_name));
                            if let Ok(mut buf) = buffer_ref.lock() {
                                buf.set_status_banner(Some(format!(
                                    "[ttywall] '{}' finished (exit code 0)",
                                    script_name
                                )));
                            }
                        } else {
                            let msg = format!(
                                "Script '{}' failed with exit code {} (see ttywall.log)",
                                script_name, exit_code
                            );
                            logger::error(&msg);
                            if let Ok(mut buf) = buffer_ref.lock() {
                                buf.set_status_banner(Some(msg));
                            }
                        }
                        if notify_hwnd != 0 {
                            unsafe {
                                PostMessageW(notify_hwnd, WM_APP_SCRIPT_EXITED, exit_code as usize, 0);
                            }
                        }
                    }
                })
            };

            logger::info(&format!(
                "Spawned ConPTY '{}' ({}x{})",
                bat_path.display(),
                cols,
                rows
            ));

            Ok(Self {
                h_pc,
                h_job,
                pipe_in,
                h_pipe_out: pty_out_read,
                paused,
                stopping,
                pending_draw,
                reader_thread: Some(reader_thread),
                waiter_thread: Some(waiter_thread),
            })
    }

    #[inline]
    pub fn has_pending_draw(&self) -> bool {
        self.pending_draw.load(Ordering::Acquire)
    }

    #[inline]
    pub fn clear_pending_draw(&self) {
        self.pending_draw.store(false, Ordering::Release);
    }

    pub fn set_paused(&self, paused: bool) {
        let mut guard = self.paused.0.lock().unwrap();
        *guard = paused;
        self.paused.1.notify_all();
    }

    pub fn resize(&self, cols: u16, rows: u16) {
        if self.h_pc != 0 {
            let size = COORD {
                X: cols.max(20) as i16,
                Y: rows.max(10) as i16,
            };
            unsafe {
                ResizePseudoConsole(self.h_pc, size);
            }
        }
    }

    pub fn stop(&mut self) {
        self.stopping.store(true, Ordering::Release);
        {
            let mut guard = self.paused.0.lock().unwrap();
            *guard = false;
            self.paused.1.notify_all();
        }

        unsafe {
            // 1. Kill entire process tree (cmd, powershell, csc, children) immediately.
            if self.h_job != 0 {
                TerminateJobObject(self.h_job, 0);
                CloseHandle(self.h_job);
                self.h_job = 0;
            }

            // 2. Close input pipe safely under lock.
            if let Ok(mut in_guard) = self.pipe_in.lock() {
                if *in_guard != 0 {
                    CloseHandle(*in_guard);
                    *in_guard = 0;
                }
            }

            // 3. Close ConPTY while reader thread is still draining h_pipe_out so it never deadlocks.
            if self.h_pc != 0 {
                ClosePseudoConsole(self.h_pc);
                self.h_pc = 0;
            }
        }

        if let Some(h) = self.reader_thread.take() {
            let _ = h.join();
        }
        if let Some(h) = self.waiter_thread.take() {
            let _ = h.join();
        }

        unsafe {
            if self.h_pipe_out != 0 {
                CloseHandle(self.h_pipe_out);
                self.h_pipe_out = 0;
            }
        }
    }
}

impl Drop for ConPtySession {
    fn drop(&mut self) {
        self.stop();
    }
}
