//! Transcribes a voice message with a program the user already has (whisper.cpp,
//! transcribe.cpp, a script of their own). Off by default.
//!
//! `voice-transcribe.js` decodes the message in the page, which already holds it
//! decrypted, and sends it here as a 16 kHz mono WAV. whatRust writes it to a
//! private temporary folder, runs the command saved in Settings on it and hands
//! the text back. whatRust itself sends nothing over the network.
//!
//! The page supplies only the audio. It cannot read or change the command
//! (`get_settings` / `set_settings` are closed to it), and the command runs
//! without a shell, so nothing in a message can become an argument.

use crate::i18n::tr;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Webview};

pub const COMMAND_MAX_CHARS: usize = 4096;
const INPUT: &str = "{input}";
const OUTPUT: &str = "{output}";
const MAX_AUDIO_BYTES: usize = 32 * 1024 * 1024;
const MAX_TEXT_BYTES: u64 = 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(10 * 60);
const POLL: Duration = Duration::from_millis(50);

static BUSY: AtomicBool = AtomicBool::new(false);
static SEQUENCE: AtomicU32 = AtomicU32::new(0);

/// Held while a transcription runs, so a page cannot pile up processes.
struct Running;

impl Running {
    fn claim() -> Option<Self> {
        (!BUSY.swap(true, Ordering::SeqCst)).then_some(Running)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        BUSY.store(false, Ordering::SeqCst);
    }
}

/// A folder only this user can read, removed with the audio when dropped.
struct Workspace(PathBuf);

impl Workspace {
    fn create() -> std::io::Result<Self> {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let path = std::env::temp_dir().join(format!(
            "whatrust-voice-{}-{nanos}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&path)?;
        Ok(Workspace(path))
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Debug, PartialEq)]
enum Failure {
    Start,
    Exit,
    Timeout,
}

/// Splits the saved command into a program and its arguments. Double quotes
/// group words; a backslash is an ordinary character, as in a Windows path.
/// `None` for an empty command or a quote left open.
pub fn parse_command(line: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut started = false;
    let mut quoted = false;
    for c in line.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                started = true;
            }
            c if c.is_whitespace() && !quoted => {
                if started {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            c => {
                word.push(c);
                started = true;
            }
        }
    }
    if quoted {
        return None;
    }
    if started {
        words.push(word);
    }
    words
        .first()
        .is_some_and(|p| !p.is_empty())
        .then_some(words)
}

/// Fills in the file placeholders. Without `{input}` the audio goes last.
fn fill(words: &[String], input: &Path, output: &Path) -> Vec<String> {
    let input = input.to_string_lossy();
    let output = output.to_string_lossy();
    let mut filled: Vec<String> = words
        .iter()
        .map(|w| w.replace(INPUT, &input).replace(OUTPUT, &output))
        .collect();
    if !words.iter().any(|w| w.contains(INPUT)) {
        filled.push(input.into_owned());
    }
    filled
}

fn is_wav(bytes: &[u8]) -> bool {
    bytes.len() > 44 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WAVE"
}

fn read_text(source: impl Read) -> String {
    let mut bytes = Vec::new();
    let _ = source.take(MAX_TEXT_BYTES).read_to_end(&mut bytes);
    String::from_utf8_lossy(&bytes).trim().to_string()
}

fn run(words: &[String], wav: Option<&[u8]>, timeout: Duration) -> Result<String, Failure> {
    let mut command = Command::new(&words[0]);
    command
        .args(&words[1..])
        .stdin(if wav.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(target_os = "linux")]
    for (key, value) in crate::opener::host_env_overrides(std::env::vars_os()) {
        match value {
            Some(v) => command.env(key, v),
            None => command.env_remove(key),
        };
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command.spawn().map_err(|_| Failure::Start)?;
    let stdout = child.stdout.take().ok_or(Failure::Start)?;
    let writer = if let Some(audio) = wav {
        let mut stdin = child.stdin.take().ok_or(Failure::Start)?;
        let audio = audio.to_vec();
        Some(std::thread::spawn(move || {
            let _ = std::io::Write::write_all(&mut stdin, &audio);
        }))
    } else {
        None
    };
    let reader = std::thread::spawn(move || {
        let mut stdout = stdout;
        let text = read_text(&mut stdout);
        let _ = std::io::copy(&mut stdout, &mut std::io::sink());
        text
    });
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => {
                if let Some(writer) = writer {
                    let _ = writer.join();
                }
                return reader.join().map_err(|_| Failure::Exit);
            }
            Ok(Some(_)) => return Err(Failure::Exit),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(POLL),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(Failure::Timeout);
            }
            Err(_) => return Err(Failure::Exit),
        }
    }
}

fn transcribe(words: &[String], wav: &[u8], timeout: Duration) -> Result<String, Failure> {
    let uses_output = words.iter().any(|w| w.contains(OUTPUT));
    let uses_input = words.iter().any(|w| w.contains(INPUT));
    if !uses_input && !uses_output {
        return run(words, Some(wav), timeout);
    }
    let workspace = Workspace::create().map_err(|_| Failure::Start)?;
    let input = workspace.0.join("voice.wav");
    let output = workspace.0.join("transcript.txt");
    std::fs::write(&input, wav).map_err(|_| Failure::Start)?;
    let printed = run(&fill(words, &input, &output), None, timeout)?;
    if uses_output {
        let file = std::fs::File::open(&output).map_err(|_| Failure::Exit)?;
        return Ok(read_text(file));
    }
    Ok(printed)
}

/// Transcribe the voice message the page just decoded. The log records only
/// sizes and the outcome, never the text.
#[tauri::command]
pub async fn transcribe_voice(
    window: Webview,
    app: AppHandle,
    wav: Vec<u8>,
) -> Result<String, String> {
    crate::integration::remote(&window)?;
    crate::lock::require_unlocked(&app)?;
    if !crate::commands::account_in_front(&app, &window) {
        return Err("not in front".into());
    }
    let settings = crate::settings::load(&app);
    if !settings.transcribe_voice {
        return Err("disabled".into());
    }
    let words = parse_command(&settings.transcribe_command)
        .ok_or_else(|| tr("Informe um comando de transcrição válido.").into_owned())?;
    if wav.len() > MAX_AUDIO_BYTES {
        return Err("too large".into());
    }
    let audio = wav;
    if !is_wav(&audio) {
        return Err("not a wav".into());
    }
    let running =
        Running::claim().ok_or_else(|| tr("Já há uma transcrição em andamento.").into_owned())?;
    let size = audio.len();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let _running = running;
        transcribe(&words, &audio, TIMEOUT)
    })
    .await
    .map_err(|e| e.to_string())?;
    crate::dlog::log(&format!(
        "voice: {size} bytes, {}",
        match &result {
            Ok(_) => "ok",
            Err(Failure::Start) => "could not start",
            Err(Failure::Exit) => "command failed",
            Err(Failure::Timeout) => "timed out",
        }
    ));
    result.map_err(|failure| {
        match failure {
            Failure::Start => tr("Não foi possível iniciar o comando de transcrição."),
            Failure::Exit => tr("O comando de transcrição falhou."),
            Failure::Timeout => tr("A transcrição demorou demais e foi cancelada."),
        }
        .into_owned()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(list: &[&str]) -> Vec<String> {
        list.iter().map(|w| w.to_string()).collect()
    }

    #[test]
    fn commands_split_on_spaces_and_keep_quoted_paths() {
        assert_eq!(
            parse_command(r#"  "C:\Program Files\stt.exe" -m "my model.bin"  -l ar "" {input}"#),
            Some(words(&[
                r"C:\Program Files\stt.exe",
                "-m",
                "my model.bin",
                "-l",
                "ar",
                "",
                "{input}"
            ]))
        );
        assert_eq!(parse_command("   "), None);
        assert_eq!(parse_command(r#""" -m x"#), None);
        assert_eq!(parse_command(r#"stt "open"#), None);
    }

    #[test]
    fn shell_syntax_stays_a_plain_argument() {
        assert_eq!(
            parse_command("stt {input}; rm $HOME | cat"),
            Some(words(&["stt", "{input};", "rm", "$HOME", "|", "cat"]))
        );
    }

    #[test]
    fn placeholders_are_filled_and_the_audio_is_appended_without_one() {
        let (input, output) = (Path::new("a b.wav"), Path::new("t.txt"));
        assert_eq!(
            fill(
                &words(&["stt", "--in={input}", "-o", "{output}"]),
                input,
                output
            ),
            words(&["stt", "--in=a b.wav", "-o", "t.txt"])
        );
        assert_eq!(
            fill(&words(&["stt", "-x"]), input, output),
            words(&["stt", "-x", "a b.wav"])
        );
    }

    #[test]
    fn only_wav_audio_is_accepted() {
        let mut wav = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
        assert!(!is_wav(&wav));
        wav.resize(64, 0);
        assert!(is_wav(&wav));
        wav[0] = b'X';
        assert!(!is_wav(&wav));
    }

    #[test]
    fn a_missing_program_is_reported() {
        assert_eq!(
            transcribe(&words(&["whatrust-no-such-program"]), b"x", TIMEOUT),
            Err(Failure::Start)
        );
    }

    #[test]
    fn one_transcription_runs_at_a_time() {
        let first = Running::claim().expect("free");
        assert!(Running::claim().is_none());
        drop(first);
        assert!(Running::claim().is_some());
    }

    #[cfg(unix)]
    fn script(body: &str) -> Vec<String> {
        words(&["sh", "-c", body, "stt", INPUT, OUTPUT])
    }

    #[cfg(unix)]
    #[test]
    fn output_comes_from_stdout_or_from_the_output_file() {
        let stdout = words(&["sh", "-c", "cat \"$1\"", "stt", INPUT]);
        assert_eq!(
            transcribe(&stdout, " مرحبا \n".as_bytes(), TIMEOUT),
            Ok("مرحبا".into())
        );
        assert_eq!(
            transcribe(&script("echo noise; cat \"$1\" > \"$2\""), b"text", TIMEOUT),
            Ok("text".into())
        );
        assert_eq!(
            transcribe(&script("echo noise"), b"text", TIMEOUT),
            Err(Failure::Exit)
        );
    }

    #[cfg(unix)]
    #[test]
    fn failures_and_timeouts_are_told_apart() {
        assert_eq!(
            transcribe(&words(&["sh", "-c", "exit 3"]), b"x", TIMEOUT),
            Err(Failure::Exit)
        );
        assert_eq!(
            run(&words(&["sleep", "30"]), None, Duration::from_millis(200)),
            Err(Failure::Timeout)
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_audio_folder_is_private_and_removed() {
        use std::os::unix::fs::PermissionsExt;
        let workspace = Workspace::create().unwrap();
        let path = workspace.0.clone();
        std::fs::write(path.join("voice.wav"), b"x").unwrap();
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o700
        );
        drop(workspace);
        assert!(!path.exists());
    }
}
