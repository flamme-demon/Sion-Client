//! Read-only, numeric resource samples for diagnosing long-running GPU growth.
//! No process names, command lines, account data or file paths are collected.
use serde::Serialize;
use std::{collections::HashSet, fs, path::Path};

#[derive(Serialize)]
pub struct Sample {
    process_rss_bytes: Option<u64>,
    process_peak_rss_bytes: Option<u64>,
    /// Anonymous part of the RSS (heaps, stacks, driver buffers).
    process_anon_bytes: Option<u64>,
    /// Anonymous memory backed by transparent huge pages (see huge_pages.rs).
    process_huge_pages_bytes: Option<u64>,
    /// Heap of the C/C++ libraries (glibc malloc), outside jemalloc.
    #[cfg(target_env = "gnu")]
    glibc_heap: crate::glibc_heap::Heap,
    /// Heap of the Rust code (jemalloc).
    jemalloc_heap: Option<crate::jemalloc_heap::Heap>,
    drm_clients: Vec<Client>,
    system_cards: Vec<Card>,
    /// Connexions de Sion aux serveurs audio du système.
    audio_server_connections: AudioConnections,
    /// Images de l'interface et atlas de GPUI (debug), relevés par la fenêtre.
    #[cfg(debug_assertions)]
    #[serde(skip_serializing_if = "Option::is_none")]
    ui: Option<Ui>,
}
/// Occupation des images : l'atlas de GPUI (textures en VRAM, tuiles vivantes)
/// et les caches d'images décodées de l'interface (RAM).
#[cfg(debug_assertions)]
#[derive(Clone, Default, Serialize)]
pub struct Ui {
    pub atlas_textures: usize,
    pub atlas_texture_bytes: u64,
    pub atlas_tile_bytes: u64,
    pub atlas_tiles: usize,
    pub chat_images: usize,
    pub chat_image_bytes: u64,
    pub emoji_images: usize,
    pub video_frames: usize,
}
#[cfg(debug_assertions)]
static UI: std::sync::Mutex<Option<Ui>> = std::sync::Mutex::new(None);
#[cfg(debug_assertions)]
static UI_WATCH: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Vrai une seule fois : la première fenêtre lance le relevé périodique.
#[cfg(debug_assertions)]
pub fn start_ui_watch() -> bool {
    !UI_WATCH.swap(true, std::sync::atomic::Ordering::AcqRel)
}
#[cfg(debug_assertions)]
pub fn note_ui(ui: Ui) {
    if let Ok(mut slot) = UI.lock() {
        *slot = Some(ui);
    }
}
#[derive(Serialize)]
struct Client {
    driver: String,
    device: String,
    client_id: String,
    memory: std::collections::BTreeMap<String, u64>,
}
#[derive(Serialize)]
struct Card {
    card: String,
    vram_total_bytes: u64,
    vram_used_bytes: Option<u64>,
    gtt_used_bytes: Option<u64>,
}
fn kib(value: &str) -> Option<u64> {
    let mut words = value.split_whitespace();
    let number = words.next()?.parse::<u64>().ok()?;
    match (words.next(), words.next()) {
        (Some("kB" | "KiB"), None) => number.checked_mul(1024),
        (Some("B"), None) | (None, None) => Some(number),
        _ => None,
    }
}
fn field<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    text.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        (key == name).then(|| value.trim())
    })
}
fn drm_client(text: &str) -> Option<Client> {
    let driver = field(text, "drm-driver")?;
    if driver.len() > 32
        || !driver
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return None;
    }
    Some(Client {
        driver: driver.into(),
        device: field(text, "drm-pdev").unwrap_or_default().into(),
        client_id: field(text, "drm-client-id")?.into(),
        memory: text
            .lines()
            .filter_map(|line| {
                let (key, value) = line.split_once(':')?;
                (key.starts_with("drm-memory-")
                    || key.starts_with("drm-resident-")
                    || key.starts_with("drm-shared-"))
                .then(|| kib(value).map(|bytes| (format!("{key}-bytes"), bytes)))
                .flatten()
            })
            .collect(),
    })
}
/// Connexions ouvertes par Sion vers les serveurs audio. Le serveur
/// PulseAudio de PipeWire n'en accepte que 64 pour toute la session : des
/// connexions oubliées finissent par couper le son de toute la machine
/// (PipeWire saturé chez un membre, 20/12). Le relevé dit si Sion en accumule.
#[derive(Debug, Default, PartialEq, Serialize)]
pub(crate) struct AudioConnections {
    pub(crate) pulse: u32,
    pub(crate) pipewire: u32,
}

#[derive(Debug, PartialEq)]
enum AudioServer {
    Pulse,
    PipeWire,
}

/// Serveur audio d'après le chemin de sa socket : `…/pulse/native` pour
/// PulseAudio (ou son équivalent PipeWire), `…/pipewire-0` pour PipeWire.
fn audio_server(path: &Path) -> Option<AudioServer> {
    if path.ends_with("pulse/native") {
        return Some(AudioServer::Pulse);
    }
    path.file_name()?
        .to_str()?
        .starts_with("pipewire-")
        .then_some(AudioServer::PipeWire)
}

/// Sockets ouvertes par Sion vers un serveur audio : identifiant
/// (`socket:[inode]`) et serveur.
fn audio_sockets() -> Vec<(String, AudioServer)> {
    use std::mem::ManuallyDrop;
    use std::os::unix::{io::FromRawFd, net::UnixStream};
    let mut sockets = Vec::new();
    for entry in fs::read_dir("/proc/self/fd")
        .into_iter()
        .flatten()
        .flatten()
        .take(4096)
    {
        let Some(target) = fs::read_link(entry.path())
            .ok()
            .map(|target| target.to_string_lossy().into_owned())
            .filter(|target| target.starts_with("socket:"))
        else {
            continue;
        };
        let Some(fd) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse::<i32>().ok())
            .filter(|fd| *fd >= 0)
        else {
            continue;
        };
        // SAFETY: on ne prend jamais possession du descripteur : ManuallyDrop
        // ne le ferme pas, et seul `getpeername` est appelé. Fermé et réutilisé
        // entre-temps, il répond au pire une erreur ou une autre adresse.
        let stream = ManuallyDrop::new(unsafe { UnixStream::from_raw_fd(fd) });
        let Ok(peer) = stream.peer_addr() else {
            continue;
        };
        if let Some(server) = peer.as_pathname().and_then(audio_server) {
            sockets.push((target, server));
        }
    }
    sockets
}

pub(crate) fn audio_connections() -> AudioConnections {
    let mut connections = AudioConnections::default();
    for (_, server) in audio_sockets() {
        match server {
            AudioServer::Pulse => connections.pulse += 1,
            AudioServer::PipeWire => connections.pipewire += 1,
        }
    }
    connections
}

/// Identifiants des sockets PulseAudio de Sion : une reconstruction du moteur
/// audio doit en changer, pas en ajouter.
#[cfg(test)]
pub(crate) fn pulse_socket_ids() -> Vec<String> {
    audio_sockets()
        .into_iter()
        .filter(|(_, server)| *server == AudioServer::Pulse)
        .map(|(id, _)| id)
        .collect()
}

fn number(path: impl AsRef<Path>) -> Option<u64> {
    fs::read_to_string(path).ok()?.trim().parse().ok()
}
pub fn sample() -> Sample {
    let status = fs::read_to_string("/proc/self/status").unwrap_or_default();
    let mut seen = HashSet::new();
    let drm_clients = fs::read_dir("/proc/self/fdinfo")
        .into_iter()
        .flatten()
        .flatten()
        .take(4096)
        .filter_map(|entry| drm_client(&fs::read_to_string(entry.path()).ok()?))
        .filter(|client| seen.insert((client.device.clone(), client.client_id.clone())))
        .collect();
    let system_cards = fs::read_dir("/sys/class/drm")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let card = entry.file_name().to_string_lossy().into_owned();
            if !card
                .strip_prefix("card")
                .is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
            {
                return None;
            }
            let device = entry.path().join("device");
            Some(Card {
                card,
                vram_total_bytes: number(device.join("mem_info_vram_total"))?,
                vram_used_bytes: number(device.join("mem_info_vram_used")),
                gtt_used_bytes: number(device.join("mem_info_gtt_used")),
            })
        })
        .collect();
    Sample {
        process_rss_bytes: field(&status, "VmRSS").and_then(kib),
        process_peak_rss_bytes: field(&status, "VmHWM").and_then(kib),
        process_anon_bytes: field(&status, "RssAnon").and_then(kib),
        process_huge_pages_bytes: fs::read_to_string("/proc/self/smaps_rollup")
            .ok()
            .and_then(|rollup| field(&rollup, "AnonHugePages").and_then(kib)),
        #[cfg(target_env = "gnu")]
        glibc_heap: crate::glibc_heap::sample(),
        jemalloc_heap: crate::jemalloc_heap::sample(),
        drm_clients,
        system_cards,
        audio_server_connections: audio_connections(),
        #[cfg(debug_assertions)]
        ui: UI.lock().ok().and_then(|ui| ui.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconnait_les_sockets_des_serveurs_audio() {
        assert_eq!(
            audio_server(Path::new("/run/user/1000/pulse/native")),
            Some(AudioServer::Pulse)
        );
        assert_eq!(
            audio_server(Path::new("/run/user/1000/pipewire-0")),
            Some(AudioServer::PipeWire)
        );
        assert_eq!(
            audio_server(Path::new("/run/user/1000/pipewire-0-manager")),
            Some(AudioServer::PipeWire)
        );
        assert_eq!(audio_server(Path::new("/run/user/1000/bus")), None);
        assert_eq!(audio_server(Path::new("/tmp/native")), None);
    }

    #[test]
    fn compte_les_connexions_de_ce_processus_vers_un_serveur_audio() {
        use std::os::unix::net::{UnixListener, UnixStream};
        let dossier = std::env::temp_dir().join(format!(
            "sion-audio-connexions-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(dossier.join("pulse")).unwrap();
        let pulse = UnixListener::bind(dossier.join("pulse/native")).unwrap();
        let pipewire = UnixListener::bind(dossier.join("pipewire-0")).unwrap();
        let avant = audio_connections();
        let client_pulse = UnixStream::connect(dossier.join("pulse/native")).unwrap();
        let client_pipewire = UnixStream::connect(dossier.join("pipewire-0")).unwrap();
        let (_serveur_pulse, _) = pulse.accept().unwrap();
        let (_serveur_pipewire, _) = pipewire.accept().unwrap();
        let pendant = audio_connections();
        // D'autres tests du processus peuvent ouvrir leurs propres sockets.
        assert!(pendant.pulse > avant.pulse, "{avant:?} -> {pendant:?}");
        assert!(pendant.pipewire > avant.pipewire, "{avant:?} -> {pendant:?}");
        drop((client_pulse, client_pipewire));
        let _ = fs::remove_dir_all(&dossier);
    }
    #[test]
    fn reads_per_client_drm_counters_without_assuming_a_fixed_gpu() {
        let text = "pos:\t0\nflags:\t02000002\ndrm-driver:\tamdgpu\ndrm-pdev:\t0000:04:00.0\ndrm-client-id:\t72\ndrm-memory-vram:\t3072 KiB\ndrm-memory-gtt:\t128 KiB\ndrm-engine-gfx:\t123 ns\ndrm-resident-vram:\t2048 KiB\n";
        let client = drm_client(text).unwrap();
        assert_eq!(client.memory["drm-memory-vram-bytes"], 3 * 1024 * 1024);
        assert_eq!(client.memory["drm-resident-vram-bytes"], 2 * 1024 * 1024);
        assert_eq!(client.memory.len(), 3);
        assert!(drm_client("pos: 0\nflags: 2\n").is_none());
        assert!(drm_client("drm-driver: amdgpu\ndrm-memory-vram: 123 KiB\n").is_none());
        assert_eq!(kib("18446744073709551615 KiB"), None);
        assert_eq!(kib("123 ns"), None);
    }
}
