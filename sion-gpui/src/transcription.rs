//! Direct subscription to the shared native ASR engine. Only resulting text
//! is published to Matrix; microphone PCM stays in the local audio callback.
use crate::i18n::t;
use anyhow::Result;
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use crate::backend::Event;

pub struct Session {
    stopped: Arc<AtomicBool>,
    reader: Option<std::thread::JoinHandle<()>>,
}

impl Session {
    pub async fn start(
        core: Arc<sion_matrix::CoeurMatrix>,
        runtime: Arc<crate::runtime::Runtime>,
        events: async_channel::Sender<Event>,
        directory: PathBuf,
        session_id: Arc<std::sync::Mutex<Option<String>>>,
        room: String,
        model: String,
        language: String,
        microphone: bool,
    ) -> Result<Self> {
        let receiver = sion_asr::subscribe_output();
        let vad = directory.join("models/silero-vad-v6.2-F32.gguf");
        tokio::task::spawn_blocking(move || {
            if !vad.is_file() {
                crate::config::private_write(
                    &vad,
                    include_bytes!("../../src-tauri/resources/silero-vad-v6.2-F32.gguf"),
                )
                .map_err(|error| error.to_string())?;
            }
            sion_asr::start_native(model, language, microphone, Some(vad))
        })
        .await?
        .map_err(anyhow::Error::msg)?;
        let stopped = Arc::new(AtomicBool::new(false));
        let stop = stopped.clone();
        let reader = std::thread::Builder::new().name("sion-transcript-publish".into()).spawn(move || {
            while !stop.load(Ordering::Acquire) {
                match receiver.recv_timeout(Duration::from_millis(100)) {
                    Ok(line) => {
                        let value = serde_json::from_str::<Value>(&line).unwrap_or_default();
                        match value["type"].as_str() {
                            Some("segment") => {
                                let text = value["text"].as_str().unwrap_or_default();
                                if !text.trim().is_empty() {
                                    let session = session_id.lock().unwrap_or_else(|error| error.into_inner()).clone();
                                    let result = runtime.block_on(async { tokio::time::timeout(Duration::from_secs(15), core.envoyer_evenement(&room, "com.sion.transcript", json!({ "text": text, "t0": value["t0"], "t1": value["t1"], "session": session, "v": 1 }))).await });
                                    if !matches!(result, Ok(Ok(_))) {
                                        let _ = events.send_blocking(Event::Failed { id: None, message: "Publication de la transcription impossible ou trop lente".into() });
                                    }
                                }
                            }
                            Some("ready") => { let _ = events.send_blocking(Event::Notice(t("gpui.ui.the_transcription_model_is_ready").into())); }
                            Some("error") => { let _ = events.send_blocking(Event::Failed { id: None, message: value["message"].as_str().unwrap_or("Erreur du moteur de transcription").into() }); }
                            _ => {}
                        }
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(_) => break,
                }
            }
        })?;
        Ok(Self {
            stopped,
            reader: Some(reader),
        })
    }

    pub fn stop(mut self) {
        self.stopped.store(true, Ordering::Release);
        sion_asr::shutdown();
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}
