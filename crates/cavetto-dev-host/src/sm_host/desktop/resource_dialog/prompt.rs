//! An OS-owned confirmation outside the scriptable scene. No input is
//! interpolated into code, the window title, or process arguments.
use std::{
    io::{self, Write},
    path::Path,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

const APPROVED: i32 = 42;
const TITLE: &str = "Cavetto - Resource access";

fn command() -> Option<Command> {
    if cfg!(target_os = "linux")
        && std::env::var_os("DISPLAY").is_some()
        && Path::new("/usr/bin/xmessage").is_file()
    {
        let mut cmd = Command::new("/usr/bin/xmessage");
        cmd.args([
            "-center",
            "-title",
            TITLE,
            "-buttons",
            "Cancel:0,Approve:42",
            "-default",
            "Cancel",
            "-file",
            "-",
        ]);
        return Some(cmd);
    }
    if cfg!(target_os = "macos") && Path::new("/usr/bin/osascript").is_file() {
        let mut cmd = Command::new("/usr/bin/osascript");
        cmd.args(["-l", "JavaScript", "-e", r#"
            ObjC.import("Foundation");
            ObjC.import("stdlib");
            const app = Application.currentApplication();
            app.includeStandardAdditions = true;
            const bytes = $.NSFileHandle.fileHandleWithStandardInput.readDataToEndOfFile;
            const text = ObjC.unwrap($.NSString.alloc.initWithDataEncoding(bytes, $.NSUTF8StringEncoding));
            if (text && app.displayDialog(text, {
                withTitle:"Cavetto - Resource access", buttons:["Cancel", "Approve"],
                defaultButton:"Cancel", cancelButton:"Cancel"
            }).buttonReturned === "Approve") $.exit(42);
        "#]);
        return Some(cmd);
    }
    None
}

pub(super) fn available() -> bool {
    command().is_some()
}

pub(super) struct Prompt {
    child: Child,
    started: Instant,
}

impl Prompt {
    pub(super) fn open(message: &str) -> io::Result<Self> {
        if message.is_empty()
            || message.len() > 6144
            || !message
                .bytes()
                .all(|byte| byte == b'\n' || matches!(byte, 32..=126))
        {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let mut cmd = command().ok_or(io::ErrorKind::Unsupported)?;
        let child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        let mut prompt = Self {
            child,
            started: Instant::now(),
        };
        prompt
            .child
            .stdin
            .take()
            .ok_or(io::ErrorKind::BrokenPipe)?
            .write_all(message.as_bytes())?;
        Ok(prompt)
    }

    pub(super) fn poll(&mut self) -> io::Result<Option<bool>> {
        if self.started.elapsed() > Duration::from_secs(120) {
            return Ok(Some(false));
        }
        Ok(self
            .child
            .try_wait()?
            .map(|status| status.code() == Some(APPROVED)))
    }
}

impl Drop for Prompt {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
