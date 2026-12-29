//! Invitation links opened from the system: `matrix:` (MSC2312), `sion:`
//! (https://join.sionchat.fr page) and matrix.to or Sion page links passed as
//! an argument.
//!
//! A single Sion per profile (`profile.lock` lock, main.rs): the browser starts
//! Sion again with the link, this second process hands it to the open window
//! then stops. The channel is private to the user: Unix socket in
//! `$XDG_RUNTIME_DIR` (Linux), named pipe that refuses the remote clients
//! (Windows). One UTF-8 line per start: the link, or nothing to bring the
//! window to the front; the window answers `ok`.
//!
//! On Linux, Sion declares itself as the handler of both schemes
//! (`~/.local/share/applications/com.sion.gpui.desktop`): an AppImage has no
//! installer. On Windows, the NSIS installer writes the keys.
use crate::backend::Event;
use std::path::Path;
use std::time::Duration;

/// A real link fits in a few hundred bytes (`MAX_ADRESSE_OCTETS`).
const MAX_MESSAGE: usize = 8 * 1024;
const TIMEOUT: Duration = Duration::from_secs(3);

/// Supported link: Matrix and Sion schemes, matrix.to and Sion pages.
pub fn is_link(text: &str) -> bool {
    let text = text.trim();
    ["matrix:", "sion:", "https://matrix.to/", crate::backend::LIEN_SION]
        .iter()
        .any(|prefix| {
            text.len() > prefix.len()
                && text.is_char_boundary(prefix.len())
                && text[..prefix.len()].eq_ignore_ascii_case(prefix)
        })
}

/// First argument that is a link (the browser passes `%U`, the Windows
/// installer `"%1"`). The options of the harness (`--preview=…`) are ignored.
pub fn link_from_args(args: impl IntoIterator<Item = String>) -> Option<String> {
    args.into_iter()
        .skip(1)
        .map(|argument| argument.trim().to_owned())
        .find(|argument| is_link(argument) && argument.len() <= MAX_MESSAGE)
}

/// Received content: `None` when it is unreadable or too long, `Some(None)` for
/// "show yourself", `Some(Some(link))` for a link. A line that is not a
/// supported link counts as a simple wake-up: nothing else is run on the word
/// of another process.
fn parse_message(bytes: &[u8]) -> Option<Option<String>> {
    if bytes.len() > MAX_MESSAGE {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    let line = text.split('\n').next().unwrap_or_default().trim();
    Some(is_link(line).then(|| line.to_owned()))
}

fn message(link: Option<&str>) -> Vec<u8> {
    let mut line = link.unwrap_or_default().replace(['\n', '\r'], "").into_bytes();
    line.push(b'\n');
    line
}

/// Stable name of the channel of a profile: two profiles (tests, previews)
/// never talk to each other.
fn endpoint_name(directory: &Path) -> String {
    use sha2::{Digest, Sha256};
    let directory = directory.canonicalize().unwrap_or_else(|_| directory.to_path_buf());
    let digest = Sha256::digest(directory.to_string_lossy().as_bytes());
    let hex: String = digest.iter().take(8).map(|byte| format!("{byte:02x}")).collect();
    format!("sion-gpui-{hex}")
}

#[cfg(unix)]
fn socket_path(directory: &Path) -> std::path::PathBuf {
    // `$XDG_RUNTIME_DIR` is private (0700) and emptied at logout; otherwise the
    // profile itself, private too.
    match std::env::var_os("XDG_RUNTIME_DIR")
        .map(std::path::PathBuf::from)
        .filter(|runtime| runtime.is_dir())
    {
        Some(runtime) => runtime.join(format!("{}.sock", endpoint_name(directory))),
        None => directory.join("instance.sock"),
    }
}

#[cfg(windows)]
fn pipe_name(directory: &Path) -> String {
    format!(r"\\.\pipe\{}", endpoint_name(directory))
}

/// Hands the link (or a simple wake-up) to the Sion already open on this
/// profile. `false` when nobody answers: version without a channel, or frozen
/// window.
pub fn forward(directory: &Path, link: Option<&str>) -> bool {
    match send(directory, &message(link)) {
        Ok(answer) => answer.starts_with(b"ok"),
        Err(error) => {
            eprintln!("Sion Client : la fenêtre ouverte ne répond pas ({error}).");
            false
        }
    }
}

#[cfg(unix)]
fn send(directory: &Path, line: &[u8]) -> std::io::Result<Vec<u8>> {
    use std::io::{Read, Write};
    let mut stream = std::os::unix::net::UnixStream::connect(socket_path(directory))?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    stream.write_all(line)?;
    stream.shutdown(std::net::Shutdown::Write)?;
    let mut answer = Vec::new();
    stream.take(16).read_to_end(&mut answer)?;
    Ok(answer)
}

#[cfg(windows)]
fn send(directory: &Path, line: &[u8]) -> std::io::Result<Vec<u8>> {
    use std::io::{Read, Write};
    // ERROR_PIPE_BUSY: the pipe instance has just been taken, the next one
    // arrives at once.
    const PIPE_BUSY: i32 = 231;
    let name = pipe_name(directory);
    let mut tries = 0;
    let mut pipe = loop {
        match std::fs::OpenOptions::new().read(true).write(true).open(&name) {
            Ok(pipe) => break pipe,
            Err(error) if error.raw_os_error() == Some(PIPE_BUSY) && tries < 40 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(error) => return Err(error),
        }
    };
    pipe.write_all(line)?;
    // Reading a Windows pipe has no timeout: it runs on a thread whose answer
    // is only awaited for `TIMEOUT`.
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut answer = [0u8; 16];
        let read = pipe.read(&mut answer).map(|count| answer[..count].to_vec());
        let _ = sender.send(read);
    });
    receiver
        .recv_timeout(TIMEOUT)
        .map_err(|_| std::io::Error::from(std::io::ErrorKind::TimedOut))?
}

/// Listens to the next starts on this profile, for the whole life of the
/// application. Called once the profile lock is held: a channel left by a Sion
/// that was killed is stale and replaced.
pub fn listen(directory: &Path, runtime: &tokio::runtime::Runtime, events: async_channel::Sender<Event>) {
    #[cfg(unix)]
    {
        let path = socket_path(directory);
        runtime.spawn(async move {
            let _ = std::fs::remove_file(&path);
            let listener = match tokio::net::UnixListener::bind(&path) {
                Ok(listener) => listener,
                Err(error) => {
                    log::warn!("[Sion][liens] canal d'instance indisponible : {error}");
                    return;
                }
            };
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
            }
            loop {
                match listener.accept().await {
                    Ok((stream, _)) => {
                        tokio::spawn(serve(stream, events.clone()));
                    }
                    Err(error) => {
                        log::warn!("[Sion][liens] connexion refusée : {error}");
                        tokio::time::sleep(Duration::from_millis(200)).await;
                    }
                }
            }
        });
    }
    #[cfg(windows)]
    {
        use tokio::net::windows::named_pipe::ServerOptions;
        let name = pipe_name(directory);
        runtime.spawn(async move {
            let create = |first: bool| {
                ServerOptions::new()
                    .first_pipe_instance(first)
                    .reject_remote_clients(true)
                    .create(&name)
            };
            let mut server = match create(true) {
                Ok(server) => server,
                Err(error) => {
                    log::warn!("[Sion][liens] canal d'instance indisponible : {error}");
                    return;
                }
            };
            loop {
                if let Err(error) = server.connect().await {
                    log::warn!("[Sion][liens] connexion refusée : {error}");
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    match create(false) {
                        Ok(next) => server = next,
                        Err(_) => return,
                    }
                    continue;
                }
                // A new pipe instance waits before this one is served.
                let next = match create(false) {
                    Ok(next) => next,
                    Err(error) => {
                        log::warn!("[Sion][liens] canal d'instance interrompu : {error}");
                        return;
                    }
                };
                let connected = std::mem::replace(&mut server, next);
                tokio::spawn(serve(connected, events.clone()));
            }
        });
    }
}

async fn serve<S>(mut stream: S, events: async_channel::Sender<Event>)
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut buffer = Vec::new();
    let read = tokio::time::timeout(TIMEOUT, async {
        let mut chunk = [0u8; 1024];
        loop {
            let count = stream.read(&mut chunk).await?;
            if count == 0 {
                break;
            }
            buffer.extend_from_slice(&chunk[..count]);
            if buffer.contains(&b'\n') || buffer.len() > MAX_MESSAGE {
                break;
            }
        }
        Ok::<_, std::io::Error>(())
    })
    .await;
    if !matches!(read, Ok(Ok(()))) {
        return;
    }
    let Some(link) = parse_message(&buffer) else {
        return;
    };
    if events.send(Event::Activate { link }).await.is_ok() {
        let _ = stream.write_all(b"ok\n").await;
        let _ = stream.flush().await;
    }
}

/// Desktop launcher (Linux): name, icon and `matrix:` and `sion:` schemes. It
/// targets the AppImage itself, not its temporary mount. The global shortcuts
/// portal also identifies Sion by this file.
#[cfg(target_os = "linux")]
pub fn desktop_entry(executable: &Path) -> String {
    let executable = executable
        .to_string_lossy()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('`', "\\`")
        .replace('$', "\\$")
        .replace('%', "%%");
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Sion Client\n\
         Comment=Voice and text chat on Matrix\n\
         Comment[fr]=Salons vocaux et discussions sur Matrix\n\
         Exec=\"{executable}\" %U\n\
         Icon=com.sion.gpui\n\
         Terminal=false\n\
         Categories=Network;Chat;InstantMessaging;\n\
         MimeType=x-scheme-handler/matrix;x-scheme-handler/sion;\n\
         StartupWMClass=com.sion.gpui\n"
    )
}

/// Writes the launcher and its icon, then refreshes the MIME type index when
/// the launcher has changed: the browser then offers Sion for the `matrix:`
/// links without choosing it in place of the user.
#[cfg(target_os = "linux")]
pub fn register_desktop_entry() -> anyhow::Result<()> {
    let data = directories::BaseDirs::new()
        .ok_or_else(|| anyhow::anyhow!(crate::i18n::t("gpui.ui.user_folder_unavailable")))?
        .data_dir()
        .to_path_buf();
    let applications = data.join("applications");
    std::fs::create_dir_all(&applications)?;
    let executable = match crate::updater::installation() {
        Some(crate::updater::Installation::AppImage(appimage)) => appimage,
        _ => std::env::current_exe()?,
    };
    let icon = data.join("icons/hicolor/128x128/apps/com.sion.gpui.png");
    let icon_bytes: &[u8] = include_bytes!("../../src-tauri/icons/128x128.png");
    if std::fs::read(&icon).ok().as_deref() != Some(icon_bytes) {
        std::fs::create_dir_all(icon.parent().expect("dossier de l'icône"))?;
        std::fs::write(&icon, icon_bytes)?;
    }
    let path = applications.join("com.sion.gpui.desktop");
    let entry = desktop_entry(&executable);
    if std::fs::read_to_string(&path).ok().as_deref() == Some(entry.as_str()) {
        return Ok(());
    }
    std::fs::write(&path, entry)?;
    // Missing on some desktops: GLib then reads the launchers by itself.
    if let Ok(mut child) = std::process::Command::new("update-desktop-database")
        .arg(&applications)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{endpoint_name, is_link, link_from_args, message, parse_message};

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    #[test]
    fn the_first_supported_link_among_the_arguments_is_kept() {
        assert_eq!(
            link_from_args(args(&["sion-gpui", "--flag", "matrix:roomid/a:b?via=b"])).as_deref(),
            Some("matrix:roomid/a:b?via=b")
        );
        assert_eq!(
            link_from_args(args(&["sion-gpui", " sion:r/equipe:sionchat.fr "])).as_deref(),
            Some("sion:r/equipe:sionchat.fr")
        );
        assert_eq!(
            link_from_args(args(&["sion-gpui", "https://join.sionchat.fr/#/!a:b"])).as_deref(),
            Some("https://join.sionchat.fr/#/!a:b")
        );
        // The program itself is never taken for a link.
        assert_eq!(link_from_args(args(&["matrix:roomid/a:b"])), None);
        assert_eq!(link_from_args(args(&["sion-gpui", "https://example.com/", "matrix:"])), None);
        assert!(is_link("MATRIX:r/a:b"));
        assert!(!is_link("sion:"));
        assert!(!is_link("file:///etc/passwd"));
    }

    #[test]
    fn a_message_carries_one_link_or_only_wakes_the_window() {
        assert_eq!(parse_message(&message(Some("matrix:r/a:b"))), Some(Some("matrix:r/a:b".into())));
        assert_eq!(parse_message(&message(None)), Some(None));
        // What is not a supported link only wakes up.
        assert_eq!(parse_message(b"--uninstall\n"), Some(None));
        assert_eq!(parse_message(b"matrix:r/a:b\nautre chose\n"), Some(Some("matrix:r/a:b".into())));
        assert_eq!(parse_message(&[0xff, 0xfe, b'\n']), None);
        assert_eq!(parse_message(&vec![b'a'; 9000]), None);
        // A line break slipped into the link does not make two messages.
        assert_eq!(message(Some("matrix:r/a:b\nmatrix:r/c:d")), b"matrix:r/a:bmatrix:r/c:d\n");
    }

    #[test]
    fn each_profile_has_its_own_channel() {
        let first = endpoint_name(std::path::Path::new("/tmp/sion-profil-a"));
        assert_eq!(first, endpoint_name(std::path::Path::new("/tmp/sion-profil-a")));
        assert_ne!(first, endpoint_name(std::path::Path::new("/tmp/sion-profil-b")));
        assert!(first.starts_with("sion-gpui-") && first.len() == "sion-gpui-".len() + 16);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_desktop_entry_declares_both_schemes_and_quotes_the_path() {
        let entry = super::desktop_entry(std::path::Path::new("/opt/Sion $ \"beta\"/Sion 100%.AppImage"));
        assert!(entry.contains("MimeType=x-scheme-handler/matrix;x-scheme-handler/sion;\n"));
        assert!(entry.contains("Exec=\"/opt/Sion \\$ \\\"beta\\\"/Sion 100%%.AppImage\" %U\n"), "{entry}");
        assert!(entry.contains("StartupWMClass=com.sion.gpui\n"));
    }

    #[cfg(unix)]
    #[test]
    fn a_second_launch_hands_its_link_to_the_open_window() {
        let directory = tempfile::tempdir().unwrap();
        let (events, receiver) = async_channel::bounded(4);
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        super::listen(directory.path(), &runtime, events);
        let forwarded = (0..50).any(|_| {
            super::forward(directory.path(), Some("matrix:r/equipe:sionchat.fr"))
                || {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                    false
                }
        });
        assert!(forwarded, "le second lancement n'a pas trouvé la fenêtre");
        match runtime.block_on(receiver.recv()).unwrap() {
            crate::backend::Event::Activate { link } => {
                assert_eq!(link.as_deref(), Some("matrix:r/equipe:sionchat.fr"))
            }
            _ => panic!("événement inattendu"),
        }
        // A simple restart brings the window back without a link.
        assert!(super::forward(directory.path(), None));
        assert!(matches!(
            runtime.block_on(receiver.recv()).unwrap(),
            crate::backend::Event::Activate { link: None }
        ));
        runtime.shutdown_background();
    }
}
