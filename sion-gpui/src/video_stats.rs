//! Report of the WebRTC statistics of the videos (screen share, camera): one
//! line every 30 s per track, on the sending side as on the receiving side.
//!
//! It tells where the pictures of a choppy share are lost: processor or network
//! of the sender (limitation reason of the encoder), packets lost on the way,
//! pictures dropped or slowly decoded by the receiver.
//!
//! The WebRTC counters are cumulative since the start of the track: each line
//! reports the difference with the previous report of the same track. The first
//! report only sets the reference.

use crate::sync_ext::LockExt;
use livekit::webrtc::stats::{QualityLimitationReason, RtcStats};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

/// Below it, the differences are too noisy for a readable rate.
const ECART_MIN: Duration = Duration::from_secs(5);
/// A track without a report for this long is forgotten.
const OUBLI: Duration = Duration::from_secs(120);

/// Cumulative counters of a received video.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reception {
    images_recues: u64,
    images_decodees: u64,
    images_jetees: u64,
    paquets_recus: u64,
    paquets_perdus: i64,
    octets: u64,
    /// `totalFreezesDuration` is missing: the Rust field
    /// `total_freeze_duration` expects another name and would stay at zero.
    gels: u64,
    temps_decodage: f64,
    attente_tampon: f64,
    sorties_tampon: u64,
    nack: u64,
    pli: u64,
    gigue: f64,
    largeur: u32,
    hauteur: u32,
    decodeur: String,
    materiel: bool,
}

impl Reception {
    pub fn depuis(stats: &[RtcStats]) -> Option<Self> {
        let entree = stats.iter().find_map(|stats| match stats {
            RtcStats::InboundRtp(entree) if entree.stream.kind == "video" => Some(entree),
            _ => None,
        })?;
        let i = &entree.inbound;
        Some(Self {
            images_recues: i.frames_received,
            images_decodees: i.frames_decoded.into(),
            images_jetees: i.frames_dropped.into(),
            paquets_recus: entree.received.packets_received,
            paquets_perdus: entree.received.packets_lost,
            octets: i.bytes_received,
            gels: i.freeze_count.into(),
            temps_decodage: i.total_decode_time,
            attente_tampon: i.jitter_buffer_delay,
            sorties_tampon: i.jitter_buffer_emitted_count,
            nack: i.nack_count.into(),
            pli: i.pli_count.into(),
            gigue: entree.received.jitter,
            largeur: i.frame_width,
            hauteur: i.frame_height,
            decodeur: i.decoder_implementation.clone(),
            materiel: i.power_efficient_decoder,
        })
    }

    /// A replaced track (new subscription) starts again from zero.
    fn repart_de_zero(&self, avant: &Self) -> bool {
        self.octets < avant.octets || self.images_recues < avant.images_recues
    }
}

/// Cumulative counters of a sent video.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Envoi {
    images_capturees: u64,
    images_compressees: u64,
    images_envoyees: u64,
    octets: u64,
    paquets: u64,
    paquets_renvoyes: u64,
    temps_compression: f64,
    attente_envoi: f64,
    limite: QualityLimitationReason,
    /// Cumulative seconds spent limited by the processor, by the network, by
    /// something else, and without a limit.
    limite_processeur: f64,
    limite_reseau: f64,
    limite_autre: f64,
    sans_limite: f64,
    debit_cible: f64,
    debit_disponible: f64,
    perdus: i64,
    aller_retour: f64,
    nack: u64,
    pli: u64,
    largeur: u32,
    hauteur: u32,
    source_largeur: u32,
    source_hauteur: u32,
    encodeur: String,
    materiel: bool,
}

impl Envoi {
    pub fn depuis(stats: &[RtcStats]) -> Option<Self> {
        let sorties: Vec<_> = stats
            .iter()
            .filter_map(|stats| match stats {
                RtcStats::OutboundRtp(sortie) if sortie.stream.kind == "video" => Some(sortie),
                _ => None,
            })
            .collect();
        // Simulcast camera: one output per layer. The largest active layer
        // describes the picture; the bitrate adds up all the layers.
        let principale = sorties.iter().copied().max_by_key(|sortie| {
            let o = &sortie.outbound;
            (
                o.active,
                u64::from(o.frame_width) * u64::from(o.frame_height),
                sortie.sent.bytes_sent,
            )
        })?;
        let o = &principale.outbound;
        let duree = |raison: &str| {
            o.quality_limitation_durations
                .get(raison)
                .copied()
                .unwrap_or(0.)
        };
        let retour = stats
            .iter()
            .filter_map(|stats| match stats {
                RtcStats::RemoteInboundRtp(retour) if retour.stream.kind == "video" => Some(retour),
                _ => None,
            })
            .max_by_key(|retour| retour.remote_inbound.local_id == principale.rtc.id);
        let source = stats.iter().find_map(|stats| match stats {
            RtcStats::MediaSource(source) if source.source.kind == "video" => Some(&source.video),
            _ => None,
        });
        let paire = stats
            .iter()
            .filter_map(|stats| match stats {
                RtcStats::CandidatePair(paire) if paire.candidate_pair.nominated => {
                    Some(&paire.candidate_pair)
                }
                _ => None,
            })
            .max_by_key(|paire| paire.bytes_sent);
        Some(Self {
            images_capturees: source.map_or(0, |source| source.frames.into()),
            images_compressees: o.frames_encoded.into(),
            images_envoyees: o.frames_sent.into(),
            octets: sorties.iter().map(|sortie| sortie.sent.bytes_sent).sum(),
            paquets: principale.sent.packets_sent,
            paquets_renvoyes: o.retransmitted_packets_sent,
            temps_compression: o.total_encode_time,
            attente_envoi: o.total_packet_send_delay,
            limite: o.quality_limitation_reason,
            limite_processeur: duree("cpu"),
            limite_reseau: duree("bandwidth"),
            limite_autre: duree("other"),
            sans_limite: duree("none"),
            debit_cible: o.target_bitrate,
            debit_disponible: paire.map_or(0., |paire| paire.available_outgoing_bitrate),
            perdus: retour.map_or(0, |retour| retour.received.packets_lost),
            aller_retour: retour.map_or(0., |retour| retour.remote_inbound.round_trip_time),
            nack: o.nack_count.into(),
            pli: o.pli_count.into(),
            largeur: o.frame_width,
            hauteur: o.frame_height,
            source_largeur: source.map_or(0, |source| source.width),
            source_hauteur: source.map_or(0, |source| source.height),
            encodeur: o.encoder_implementation.clone(),
            materiel: o.power_efficient_encoder,
        })
    }

    /// A track published again starts from zero.
    fn repart_de_zero(&self, avant: &Self) -> bool {
        self.octets < avant.octets || self.images_compressees < avant.images_compressees
    }
}

fn par_seconde(ecart: u64, secondes: f64) -> f64 {
    ecart as f64 / secondes
}

/// Average duration in ms of a total in seconds spread over `nombre` items.
fn ms_par(cumul: f64, nombre: u64) -> f64 {
    if nombre == 0 {
        0.
    } else {
        cumul.max(0.) * 1000. / nombre as f64
    }
}

fn kbit_par_seconde(octets: u64, secondes: f64) -> f64 {
    octets as f64 * 8. / 1000. / secondes
}

/// WebRTC may not name the implementation: nothing is then claimed about the
/// hardware.
fn implementation(nom: &str, materiel: bool) -> String {
    if nom.is_empty() {
        return "?".to_owned();
    }
    format!("{nom} ({})", if materiel { "matériel" } else { "logiciel" })
}

fn raison(limite: QualityLimitationReason) -> &'static str {
    match limite {
        QualityLimitationReason::None => "aucune",
        QualityLimitationReason::Cpu => "processeur",
        QualityLimitationReason::Bandwidth => "réseau",
        QualityLimitationReason::Other => "autre",
    }
}

pub fn ligne_reception(cle: &str, avant: &Reception, apres: &Reception, duree: Duration) -> String {
    let s = duree.as_secs_f64();
    let recus = apres.paquets_recus.saturating_sub(avant.paquets_recus);
    let perdus = (apres.paquets_perdus - avant.paquets_perdus).max(0) as u64;
    let taux = if recus + perdus == 0 {
        0.
    } else {
        perdus as f64 * 100. / (recus + perdus) as f64
    };
    let decodees = apres.images_decodees.saturating_sub(avant.images_decodees);
    format!(
        "[Sion][partage] réception {cle} stats {s:.0} s : reçues {:.1}/s, décodées {:.1}/s, jetées {}, \
         paquets perdus {perdus} sur {} ({taux:.1} %), gels {}, débit {:.0} kbit/s, \
         décodage {:.1} ms/image, tampon {:.0} ms, gigue {:.0} ms, nack {}, pli {}, image {}x{}, décodeur {}",
        par_seconde(apres.images_recues.saturating_sub(avant.images_recues), s),
        par_seconde(decodees, s),
        apres.images_jetees.saturating_sub(avant.images_jetees),
        recus + perdus,
        apres.gels.saturating_sub(avant.gels),
        kbit_par_seconde(apres.octets.saturating_sub(avant.octets), s),
        ms_par(apres.temps_decodage - avant.temps_decodage, decodees),
        ms_par(
            apres.attente_tampon - avant.attente_tampon,
            apres.sorties_tampon.saturating_sub(avant.sorties_tampon)
        ),
        apres.gigue * 1000.,
        apres.nack.saturating_sub(avant.nack),
        apres.pli.saturating_sub(avant.pli),
        apres.largeur,
        apres.hauteur,
        implementation(&apres.decodeur, apres.materiel),
    )
}

pub fn ligne_envoi(source: &str, avant: &Envoi, apres: &Envoi, duree: Duration) -> String {
    let s = duree.as_secs_f64();
    let processeur = (apres.limite_processeur - avant.limite_processeur).max(0.);
    let reseau = (apres.limite_reseau - avant.limite_reseau).max(0.);
    let total = processeur
        + reseau
        + (apres.limite_autre - avant.limite_autre).max(0.)
        + (apres.sans_limite - avant.sans_limite).max(0.);
    let part = |secondes: f64| {
        if total > 0. {
            secondes * 100. / total
        } else {
            0.
        }
    };
    let compressees = apres
        .images_compressees
        .saturating_sub(avant.images_compressees);
    let tag = if source == "caméra" {
        "[Sion][caméra]"
    } else {
        "[Sion][partage]"
    };
    format!(
        "{tag} envoi {source} stats {s:.0} s : capturées {:.1}/s, compressées {:.1}/s, envoyées {:.1}/s, \
         limite actuelle {} (processeur {:.0} %, réseau {:.0} % du temps), débit {:.0} kbit/s \
         (cible {:.0}, disponible estimé {:.0}), compression {:.1} ms/image, attente d'envoi {:.1} ms, \
         perdus en route {}, renvoyés {}, aller-retour {:.0} ms, nack {}, pli {}, image {}x{} \
         (source {}x{}), encodeur {}",
        par_seconde(
            apres
                .images_capturees
                .saturating_sub(avant.images_capturees),
            s
        ),
        par_seconde(compressees, s),
        par_seconde(
            apres.images_envoyees.saturating_sub(avant.images_envoyees),
            s
        ),
        raison(apres.limite),
        part(processeur),
        part(reseau),
        kbit_par_seconde(apres.octets.saturating_sub(avant.octets), s),
        apres.debit_cible / 1000.,
        apres.debit_disponible / 1000.,
        ms_par(
            apres.temps_compression - avant.temps_compression,
            compressees
        ),
        ms_par(
            apres.attente_envoi - avant.attente_envoi,
            apres.paquets.saturating_sub(avant.paquets)
        ),
        (apres.perdus - avant.perdus).max(0),
        apres
            .paquets_renvoyes
            .saturating_sub(avant.paquets_renvoyes),
        apres.aller_retour * 1000.,
        apres.nack.saturating_sub(avant.nack),
        apres.pli.saturating_sub(avant.pli),
        apres.largeur,
        apres.hauteur,
        apres.source_largeur,
        apres.source_hauteur,
        implementation(&apres.encodeur, apres.materiel),
    )
}

static RECEPTIONS: LazyLock<Mutex<HashMap<String, (Instant, Reception)>>> =
    LazyLock::new(Default::default);
static ENVOIS: LazyLock<Mutex<HashMap<String, (Instant, Envoi)>>> = LazyLock::new(Default::default);

/// Remembers the report and returns the previous one of the same key with the
/// time difference, when it can be used.
fn echanger<T>(
    releves: &Mutex<HashMap<String, (Instant, T)>>,
    cle: &str,
    releve: T,
    maintenant: Instant,
    repart_de_zero: impl FnOnce(&T, &T) -> bool,
) -> Option<(T, T, Duration)>
where
    T: Clone,
{
    let mut releves = releves.lock_or_recover();
    releves.retain(|_, (instant, _)| maintenant.saturating_duration_since(*instant) < OUBLI);
    let precedent = releves.insert(cle.to_owned(), (maintenant, releve.clone()));
    let (instant, avant) = precedent?;
    let duree = maintenant.saturating_duration_since(instant);
    (duree >= ECART_MIN && !repart_de_zero(&releve, &avant)).then_some((avant, releve, duree))
}

/// Logs the reception of the video `cle`; returns the written line.
pub fn journaliser_reception(cle: &str, stats: &[RtcStats], maintenant: Instant) -> Option<String> {
    let releve = Reception::depuis(stats)?;
    let (avant, apres, duree) = echanger(
        &RECEPTIONS,
        cle,
        releve,
        maintenant,
        Reception::repart_de_zero,
    )?;
    let ligne = ligne_reception(cle, &avant, &apres, duree);
    log::info!("{ligne}");
    Some(ligne)
}

/// Logs the sending of the track `cle` (`source`: "écran" or "caméra"); returns
/// the written line.
pub fn journaliser_envoi(
    cle: &str,
    source: &str,
    stats: &[RtcStats],
    maintenant: Instant,
) -> Option<String> {
    let releve = Envoi::depuis(stats)?;
    let (avant, apres, duree) = echanger(&ENVOIS, cle, releve, maintenant, Envoi::repart_de_zero)?;
    let ligne = ligne_envoi(source, &avant, &apres, duree);
    log::info!("{ligne}");
    Some(ligne)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn stats(valeurs: Vec<Value>) -> Vec<RtcStats> {
        valeurs
            .into_iter()
            .map(|valeur| serde_json::from_value(valeur).expect("statistique WebRTC"))
            .collect()
    }

    fn reception(
        images: u64,
        paquets: u64,
        perdus: i64,
        octets: u64,
        decodage: f64,
    ) -> Vec<RtcStats> {
        stats(vec![
            json!({"type": "codec", "id": "C1", "timestamp": 0, "mimeType": "video/VP9"}),
            json!({
                "type": "inbound-rtp", "id": "IT1", "timestamp": 0, "kind": "video",
                "framesReceived": images, "framesDecoded": images - 3, "framesDropped": 3,
                "packetsReceived": paquets, "packetsLost": perdus, "bytesReceived": octets,
                "freezeCount": 1, "totalDecodeTime": decodage,
                "jitterBufferDelay": images as f64 * 0.08, "jitterBufferEmittedCount": images,
                "nackCount": 2, "pliCount": 0, "jitter": 0.006,
                "frameWidth": 1920, "frameHeight": 1080,
                "decoderImplementation": "libvpx", "powerEfficientDecoder": false
            }),
        ])
    }

    #[test]
    fn la_reception_rapporte_les_ecarts_entre_deux_releves() {
        let debut = Instant::now();
        let cle = "@test-reception:sionchat.fr";
        assert_eq!(
            journaliser_reception(cle, &reception(103, 1_000, 0, 1_000_000, 1.0), debut),
            None
        );
        let ligne = journaliser_reception(
            cle,
            &reception(553, 4_960, 40, 10_000_000, 3.25),
            debut + Duration::from_secs(30),
        )
        .expect("second relevé");
        assert!(
            ligne.contains("réception @test-reception:sionchat.fr stats 30 s"),
            "{ligne}"
        );
        assert!(
            ligne.contains("reçues 15.0/s, décodées 15.0/s, jetées 0"),
            "{ligne}"
        );
        assert!(
            ligne.contains("paquets perdus 40 sur 4000 (1.0 %)"),
            "{ligne}"
        );
        assert!(ligne.contains("débit 2400 kbit/s"), "{ligne}");
        assert!(ligne.contains("décodage 5.0 ms/image"), "{ligne}");
        assert!(ligne.contains("tampon 80 ms, gigue 6 ms"), "{ligne}");
        assert!(
            ligne.contains("image 1920x1080, décodeur libvpx (logiciel)"),
            "{ligne}"
        );
    }

    #[test]
    fn une_piste_qui_repart_de_zero_pose_une_nouvelle_reference() {
        let debut = Instant::now();
        let cle = "@test-reabonnement:sionchat.fr";
        journaliser_reception(cle, &reception(900, 9_000, 0, 9_000_000, 9.), debut);
        let apres = debut + Duration::from_secs(30);
        assert_eq!(
            journaliser_reception(cle, &reception(200, 2_000, 0, 2_000_000, 2.), apres),
            None
        );
        let ligne = journaliser_reception(
            cle,
            &reception(500, 5_000, 0, 5_000_000, 5.),
            apres + Duration::from_secs(30),
        );
        assert!(ligne.is_some_and(|ligne| ligne.contains("reçues 10.0/s")));
        // Two reports too close to each other do not give a rate.
        let trop_tot = apres + Duration::from_secs(32);
        assert_eq!(
            journaliser_reception(cle, &reception(520, 5_200, 0, 5_200_000, 5.2), trop_tot),
            None
        );
    }

    fn envoi(
        capturees: u64,
        compressees: u64,
        octets: u64,
        processeur: f64,
        aucune: f64,
    ) -> Vec<RtcStats> {
        stats(vec![
            json!({"type": "media-source", "id": "SV1", "timestamp": 0, "kind": "video",
                   "frames": capturees, "width": 2560, "height": 1440}),
            json!({
                "type": "outbound-rtp", "id": "OT1", "timestamp": 0, "kind": "video",
                "bytesSent": octets, "packetsSent": compressees * 10,
                "framesEncoded": compressees, "framesSent": compressees,
                "totalEncodeTime": compressees as f64 * 0.028,
                "totalPacketSendDelay": compressees as f64 * 10. * 0.003,
                "qualityLimitationReason": "cpu",
                "qualityLimitationDurations": {"none": aucune, "cpu": processeur, "bandwidth": 0.0, "other": 0.0},
                "targetBitrate": 2_500_000.0, "frameWidth": 1920, "frameHeight": 1080,
                "encoderImplementation": "SimulcastEncoderAdapter (libvpx)",
                "powerEfficientEncoder": false, "active": true
            }),
            json!({"type": "remote-inbound-rtp", "id": "RI1", "timestamp": 0, "kind": "video",
                   "localId": "OT1", "packetsLost": 4, "roundTripTime": 0.024}),
            json!({"type": "candidate-pair", "id": "CP1", "timestamp": 0, "nominated": true,
                   "bytesSent": octets, "availableOutgoingBitrate": 6_000_000.0}),
        ])
    }

    #[test]
    fn l_envoi_dit_si_le_processeur_ou_le_reseau_limite() {
        let debut = Instant::now();
        let cle = "TR_test_envoi";
        assert_eq!(
            journaliser_envoi(cle, "écran", &envoi(300, 300, 1_000_000, 0., 10.), debut),
            None
        );
        let ligne = journaliser_envoi(
            cle,
            "écran",
            &envoi(1_200, 750, 10_000_000, 24., 16.),
            debut + Duration::from_secs(30),
        )
        .expect("second relevé");
        assert!(
            ligne.starts_with("[Sion][partage] envoi écran stats 30 s"),
            "{ligne}"
        );
        assert!(
            ligne.contains("capturées 30.0/s, compressées 15.0/s, envoyées 15.0/s"),
            "{ligne}"
        );
        assert!(
            ligne.contains("limite actuelle processeur (processeur 80 %, réseau 0 % du temps)"),
            "{ligne}"
        );
        assert!(
            ligne.contains("débit 2400 kbit/s (cible 2500, disponible estimé 6000)"),
            "{ligne}"
        );
        assert!(
            ligne.contains("compression 28.0 ms/image, attente d'envoi 3.0 ms"),
            "{ligne}"
        );
        assert!(ligne.contains("aller-retour 24 ms"), "{ligne}");
        assert!(
            ligne.contains("image 1920x1080 (source 2560x1440)"),
            "{ligne}"
        );
        assert!(
            ligne.ends_with("encodeur SimulcastEncoderAdapter (libvpx) (logiciel)"),
            "{ligne}"
        );
    }

    #[test]
    fn la_camera_simulcast_decrit_sa_plus_grande_couche_et_additionne_le_debit() {
        let couche = |id: &str, largeur: u32, octets: u64, active: bool| {
            json!({"type": "outbound-rtp", "id": id, "timestamp": 0, "kind": "video",
                   "bytesSent": octets, "framesEncoded": largeur, "frameWidth": largeur,
                   "frameHeight": largeur * 9 / 16, "active": active})
        };
        let releve = Envoi::depuis(&stats(vec![
            couche("OT-q", 320, 100, true),
            couche("OT-h", 1280, 300, true),
            couche("OT-f", 1920, 0, false),
            json!({"type": "outbound-rtp", "id": "OA", "timestamp": 0, "kind": "audio", "bytesSent": 50}),
        ]))
        .expect("sorties vidéo");
        assert_eq!((releve.largeur, releve.hauteur), (1280, 720));
        assert_eq!(releve.images_compressees, 1280);
        assert_eq!(releve.octets, 400);
        assert_eq!(Envoi::depuis(&stats(vec![])), None);
    }
}
