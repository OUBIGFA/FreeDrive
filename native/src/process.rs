//! Owned helper processes; only children created by this instance are stopped.
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

pub struct Helper {
    pub child: Child,
    #[cfg(windows)]
    job: isize,
}

impl Helper {
    pub fn start(binary: &Path, args: &[String], cwd: &Path, log: &Path) -> Result<Self> {
        ensure!(binary.is_file(), "找不到组件：{}", binary.display());
        fs::create_dir_all(cwd)?;
        fs::create_dir_all(log.parent().context("日志缺少目录")?)?;
        let output = fs::OpenOptions::new().create(true).append(true).open(log)?;
        let mut cmd = command(binary);
        cmd.args(args)
            .current_dir(cwd)
            .stdout(output.try_clone()?)
            .stderr(output);
        let mut child = cmd
            .spawn()
            .with_context(|| format!("启动组件失败：{}", binary.display()))?;
        #[cfg(windows)]
        let job = match assign_job(&child) {
            Ok(job) => job,
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e);
            }
        };
        Ok(Self {
            child,
            #[cfg(windows)]
            job,
        })
    }
    pub fn running(&mut self) -> Result<bool> {
        Ok(self.child.try_wait()?.is_none())
    }
    pub fn stop(&mut self) -> Result<()> {
        if self.running()? {
            self.child.kill()?;
        }
        self.child.wait()?;
        Ok(())
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.stop();
        #[cfg(windows)]
        // SAFETY: this handle was created by assign_job and is closed exactly once.
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.job as _);
        }
    }
}

#[cfg(windows)]
fn assign_job(child: &Child) -> Result<isize> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::{Foundation::CloseHandle, System::JobObjects::*};
    // SAFETY: Win32 receives valid initialized structures and the owned child process handle.
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        ensure!(
            !job.is_null(),
            "无法创建组件进程组：{}",
            std::io::Error::last_os_error()
        );
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const _ as _,
            std::mem::size_of_val(&info) as u32,
        ) == 0
            || AssignProcessToJobObject(job, child.as_raw_handle()) == 0
        {
            let error = std::io::Error::last_os_error();
            CloseHandle(job);
            return Err(error).context("无法监管组件进程");
        }
        Ok(job as isize)
    }
}

pub fn command(binary: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut cmd = Command::new(binary);
    cmd.stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd
}

pub fn run_once(binary: &Path, args: &[String], cwd: &Path) -> Result<()> {
    // CLI administrative commands produce no credentials in the application's diagnostics.
    let mut child = command(binary)
        .args(args)
        .current_dir(cwd)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let started = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            ensure!(status.success(), "组件命令失败：{status}");
            return Ok(());
        }
        if started.elapsed() > Duration::from_secs(20) {
            child.kill()?;
            child.wait()?;
            anyhow::bail!("组件命令超时")
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

pub fn binaries(explicit: Option<PathBuf>) -> Result<PathBuf> {
    if let Some(dir) = explicit {
        return Ok(dir);
    }
    Ok(std::env::current_exe()?
        .parent()
        .context("程序目录无效")?
        .join("components"))
}
