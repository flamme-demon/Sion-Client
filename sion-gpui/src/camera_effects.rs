use std::sync::{Arc, OnceLock};

/// Same processor used by the production camera capture module, with no
/// Tauri IPC adapter. Settings are owned directly by the native views.
pub fn control() -> Arc<sion_camera_effects::Control> {
    static CONTROL: OnceLock<Arc<sion_camera_effects::Control>> = OnceLock::new();
    CONTROL
        .get_or_init(|| Arc::new(sion_camera_effects::Control::default()))
        .clone()
}
