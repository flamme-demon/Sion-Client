use super::*;
use crate::composer::{Compression, DraftFile, FileStage, MAX_FILES, Oversize};
use crate::composer_backend::{DraftBatch, PreparedFile};
#[cfg(debug_assertions)]
mod fixture;

#[derive(Default)]
pub(super) struct ComposerFiles {
    owner: String,
    pub stages: HashMap<String, FileStage>,
    previews: HashMap<String, Arc<RenderImage>>,
    pub batches: HashMap<String, DraftBatch>,
    pickers: HashMap<u64, (String, String)>,
    errors: HashMap<String, String>,
    /// Pièces jointes refusées pour leur taille, avec la compression possible.
    oversize: HashMap<String, Oversize>,
}

impl SionApp {
    #[cfg(debug_assertions)]
    pub(super) fn composer_files_status(&self) -> Value {
        json!({"files":self.active_draft_files().iter().map(|f|json!({"id":f.id,"name":f.name,"path":f.path,"owner":f.owner,"size":f.size,
            "mime":f.mime,"width":f.width,"height":f.height,"owned":f.owned,"thumbnail":self.files.previews.contains_key(&f.id),
            "stage":match self.files.stages.get(&f.id) {Some(FileStage::Preparing)=>"preparing",Some(FileStage::Compressing(_))=>"compressing",Some(FileStage::Sending)=>"sending",Some(FileStage::Error(_))=>"error",_=>"ready"},
            "compression":self.files.oversize.get(&f.id).and_then(|o|o.compression).map(|c|format!("{c:?}").to_lowercase()),
            "error":match self.files.stages.get(&f.id){Some(FileStage::Error(e))=>Some(e),_=>None},
        })).collect::<Vec<_>>(),"busy":self.attachment_busy(),"batches":self.files.batches.iter().map(|(r,b)|(r.clone(),b.request)).collect::<BTreeMap<_,_>>()})
    }
    pub(super) fn reset_composer_files(&mut self, window: &mut Window) {
        for (_, image) in self.files.previews.drain() {
            let _ = window.drop_image(image);
        }
        self.files = Default::default();
    }
    pub(super) fn restore_composer_files(&mut self) {
        let owner = self.user_id().to_owned();
        if owner.is_empty() || self.files.owner == owner {
            return;
        }
        self.files = ComposerFiles {
            owner: owner.clone(),
            ..Default::default()
        };
        for (room, files) in &self.preferences.draft_files {
            for file in files.iter().filter(|f| f.owner == owner).take(MAX_FILES) {
                self.files
                    .stages
                    .insert(file.id.clone(), FileStage::Preparing);
                self.backend.dispatch(Action::PrepareAttachment {
                    room: room.clone(),
                    file: file.clone(),
                    clipboard: None,
                });
            }
        }
    }

    pub(super) fn active_draft_files(&self) -> Vec<DraftFile> {
        self.preferences
            .active_room
            .as_ref()
            .and_then(|r| self.preferences.draft_files.get(r))
            .into_iter()
            .flatten()
            .filter(|f| f.owner == self.user_id())
            .cloned()
            .collect()
    }
    pub(super) fn attachment_busy(&self) -> bool {
        self.preferences
            .active_room
            .as_ref()
            .is_some_and(|r| self.files.batches.contains_key(r))
            || self
                .active_draft_files()
                .iter()
                .any(|f| {
                    matches!(
                        self.files.stages.get(&f.id),
                        Some(FileStage::Preparing | FileStage::Compressing(_))
                    )
                })
    }

    pub(super) fn pick_attachments(&mut self) {
        if !self.can_write() || self.edit.is_some() {
            return;
        }
        let Some(room) = self.preferences.active_room.clone() else {
            return;
        };
        let request = self.next_request();
        self.files
            .pickers
            .insert(request, (room.clone(), self.user_id().into()));
        #[cfg(debug_assertions)]
        if self.preview_mode {
            let _ = std::fs::write(
                self.backend
                    .directory
                    .join("preview-attachment-picker.json"),
                json!({"room":room,"request":request}).to_string(),
            );
            return;
        }
        self.backend
            .dispatch(Action::PickAttachments { request, room });
    }

    pub(super) fn attachment_selection(&mut self, request: u64, room: String, paths: Vec<PathBuf>) {
        if self
            .files
            .pickers
            .remove(&request)
            .is_some_and(|(r, u)| r == room && u == self.user_id())
        {
            self.add_attachment_paths(room, paths);
        }
    }

    pub(super) fn add_attachment_paths(&mut self, room: String, paths: Vec<PathBuf>) {
        let owner = self.user_id().to_owned();
        if owner.is_empty() || !self.details.get(&room).is_some_and(|d| d.peut_ecrire) {
            return;
        }
        self.files.errors.remove(&room);
        for path in paths.into_iter().take(MAX_FILES + 1) {
            let file = DraftFile::placeholder(owner.clone(), path);
            if !self.queue_attachment(&room, file, None) {
                break;
            }
        }
        self.persist();
    }

    pub(super) fn queue_attachment(
        &mut self,
        room: &str,
        file: DraftFile,
        clipboard: Option<gpui::Image>,
    ) -> bool {
        let files = self.preferences.draft_files.entry(room.into()).or_default();
        if files.iter().filter(|f| f.owner == file.owner).count() >= MAX_FILES {
            self.files.errors.insert(
                room.into(),
                t_args("gpui.attachmentCount", &[("count", MAX_FILES.to_string())]),
            );
            return false;
        }
        self.files
            .stages
            .insert(file.id.clone(), FileStage::Preparing);
        files.push(file.clone());
        self.backend.dispatch(Action::PrepareAttachment {
            room: room.into(),
            file,
            clipboard,
        });
        true
    }

    pub(super) fn attachment_prepared(
        &mut self,
        room: String,
        id: String,
        result: Result<PreparedFile, String>,
        oversize: Option<Oversize>,
        window: &mut Window,
    ) {
        match oversize {
            Some(oversize) => {
                self.files.oversize.insert(id.clone(), oversize);
            }
            None => {
                self.files.oversize.remove(&id);
            }
        }
        let slot = self
            .preferences
            .draft_files
            .get_mut(&room)
            .and_then(|files| files.iter_mut().find(|f| f.id == id));
        match (slot, result) {
            (Some(slot), Ok(prepared)) if slot.owner == prepared.file.owner => {
                *slot = prepared.file;
                self.files.stages.insert(id.clone(), FileStage::Ready);
                if let Some(old) = self.files.previews.remove(&id) {
                    let _ = window.drop_image(old);
                }
                if let Some(image) = prepared.thumbnail {
                    let active: HashSet<_> = self
                        .active_draft_files()
                        .iter()
                        .map(|f| f.id.clone())
                        .collect();
                    while self.files.previews.len() >= 40 {
                        let key = self
                            .files
                            .previews
                            .keys()
                            .find(|k| !active.contains(*k))
                            .or_else(|| self.files.previews.keys().next())
                            .cloned();
                        if let Some(key) = key {
                            if let Some(old) = self.files.previews.remove(&key) {
                                let _ = window.drop_image(old);
                            }
                        } else {
                            break;
                        }
                    }
                    self.files.previews.insert(id, image);
                }
                self.persist();
            }
            (Some(_), Err(error)) => {
                self.files.stages.insert(id, FileStage::Error(error));
            }
            (_, Ok(prepared)) => self
                .backend
                .dispatch(Action::DiscardAttachment(prepared.file)),
            _ => {}
        }
    }

    pub(super) fn remove_attachment(&mut self, id: &str, window: &mut Window) {
        if self.files.stages.get(id) == Some(&FileStage::Sending) {
            return;
        }
        let Some(room) = self.preferences.active_room.clone() else {
            return;
        };
        self.remove_room_attachment(&room, id, window);
    }
    fn remove_room_attachment(&mut self, room: &str, id: &str, window: &mut Window) {
        if matches!(self.files.stages.get(id), Some(FileStage::Compressing(_))) {
            self.backend
                .dispatch(Action::CancelAttachmentCompression(id.to_owned()));
        }
        self.files.oversize.remove(id);
        if let Some(files) = self.preferences.draft_files.get_mut(room) {
            if let Some(index) = files.iter().position(|f| f.id == id) {
                let file = files.remove(index);
                self.backend.dispatch(Action::DiscardAttachment(file));
            }
        }
        if let Some(old) = self.files.previews.remove(id) {
            let _ = window.drop_image(old);
        }
        self.files.stages.remove(id);
        self.files.errors.remove(room);
        self.persist();
    }
    /// Avancement d'une compression : ignoré si elle a été annulée.
    pub(super) fn attachment_progress(&mut self, id: String, percent: u8) {
        if let Some(stage @ FileStage::Compressing(_)) = self.files.stages.get_mut(&id) {
            *stage = FileStage::Compressing(percent.min(100));
        }
    }

    /// Compresse sur cet appareil une pièce jointe refusée pour sa taille ;
    /// la copie compressée la remplace, l'original n'est pas modifié.
    pub(super) fn compress_attachment(&mut self, id: &str) {
        if !matches!(self.files.stages.get(id), Some(FileStage::Error(_))) {
            return;
        }
        let Some(compression) = self.files.oversize.get(id).and_then(|o| o.compression) else {
            return;
        };
        let Some(room) = self.preferences.active_room.clone() else {
            return;
        };
        let Some(file) = self.active_draft_files().into_iter().find(|f| f.id == id) else {
            return;
        };
        self.files.stages.insert(id.into(), FileStage::Compressing(0));
        self.backend.dispatch(Action::CompressAttachment {
            room,
            file,
            compression,
        });
    }

    pub(super) fn retry_attachment(&mut self, id: &str) {
        if matches!(
            self.files.stages.get(id),
            Some(FileStage::Preparing | FileStage::Compressing(_) | FileStage::Sending)
        ) {
            return;
        }
        let Some(room) = self.preferences.active_room.clone() else {
            return;
        };
        let file = self.active_draft_files().into_iter().find(|f| f.id == id);
        if let Some(file) = file {
            self.files.stages.insert(id.into(), FileStage::Preparing);
            self.backend.dispatch(Action::PrepareAttachment {
                room,
                file,
                clipboard: None,
            });
        }
    }

    /// True means the attachment draft handled Send, including the busy case.
    pub(super) fn send_attachment_draft(&mut self, cx: &mut Context<Self>) -> bool {
        if self.edit.is_some() {
            return false;
        }
        let Some(room) = self.preferences.active_room.clone() else {
            return false;
        };
        let files = self.active_draft_files();
        if files.is_empty() {
            return self.files.batches.contains_key(&room);
        }
        if !self.can_write() || self.attachment_busy() {
            return true;
        }
        let text = self.composer.read(cx).value().to_string();
        // Fil ouvert : fichiers et texte partent dans le fil.
        let thread = self.open_thread_root().map(str::to_owned);
        let batch = DraftBatch {
            owner: self.user_id().into(),
            request: self.next_request(),
            room: room.clone(),
            files,
            text: text.clone(),
            reply: self.reply.clone(),
            thread,
            caption: !text.trim().is_empty() && self.reply.is_none(),
            text_transaction: uuid::Uuid::new_v4().to_string(),
        };
        self.files.errors.remove(&room);
        for f in &batch.files {
            self.files.stages.insert(f.id.clone(), FileStage::Sending);
        }
        self.files.batches.insert(room, batch.clone());
        #[cfg(debug_assertions)]
        if self.preview_mode {
            let _ = std::fs::write(self.backend.directory.join("preview-draft-send.json"),json!({"request":batch.request,"room":batch.room,"ids":batch.files.iter().map(|f|&f.id).collect::<Vec<_>>(),"text":batch.text,"reply":batch.reply,"thread":batch.thread,"caption":batch.caption}).to_string());
            return true;
        }
        self.backend.dispatch(Action::SendDraft(batch));
        true
    }

    fn clear_sent_draft_text(
        &mut self,
        batch: &DraftBatch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match &batch.thread {
            Some(root) => {
                if self.thread_panel.drafts.get(root) == Some(&batch.text) {
                    self.thread_panel.drafts.remove(root);
                }
            }
            None => {
                if self.preferences.drafts.get(&batch.room) == Some(&batch.text) {
                    self.preferences.drafts.remove(&batch.room);
                }
            }
        }
        if self.preferences.active_room.as_ref() == Some(&batch.room) {
            if self.composer.read(cx).value().as_ref() == batch.text {
                self.composer
                    .update(cx, |input, cx| input.set_value("", window, cx));
            }
            if self.reply == batch.reply {
                self.reply = None;
                self.pin_ui.composer_target = None;
            }
        }
        self.persist();
    }

    pub(super) fn attachment_sent(
        &mut self,
        request: u64,
        room: String,
        id: String,
        caption: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(batch) = self
            .files
            .batches
            .get(&room)
            .filter(|b| b.request == request && b.files.iter().any(|f| f.id == id))
            .cloned()
        else {
            return;
        };
        self.remove_room_attachment(&room, &id, window);
        if caption {
            self.clear_sent_draft_text(&batch, window, cx);
        }
    }
    pub(super) fn draft_finished(
        &mut self,
        request: u64,
        room: String,
        result: Result<(), String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self
            .files
            .batches
            .get(&room)
            .is_some_and(|b| b.request == request)
        {
            return;
        }
        let batch = self.files.batches.remove(&room).unwrap();
        match result {
            Ok(()) => self.clear_sent_draft_text(&batch, window, cx),
            Err(error) => {
                self.files.errors.insert(room.clone(), error.clone());
                let mut first = true;
                for file in batch.files {
                    if self
                        .preferences
                        .draft_files
                        .get(&room)
                        .is_some_and(|files| files.iter().any(|f| f.id == file.id))
                    {
                        self.files.stages.insert(
                            file.id,
                            if first {
                                first = false;
                                FileStage::Error(error.clone())
                            } else {
                                FileStage::Ready
                            },
                        );
                    }
                }
            }
        }
        self.persist();
    }

    pub(super) fn paste_attachment(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.blocking_overlay()
            || !self.can_write()
            || self.edit.is_some()
            || !self.composer.read(cx).focus_handle(cx).is_focused(window)
        {
            return false;
        }
        let Some(item) = cx.read_from_clipboard() else {
            return false;
        };
        let Some(room) = self.preferences.active_room.clone() else {
            return false;
        };
        if let Some(paths) = item
            .metadata()
            .and_then(|s| serde_json::from_str::<Value>(s).ok())
            .and_then(|v| {
                serde_json::from_value::<Vec<PathBuf>>(v["sion_local_files"].clone()).ok()
            })
            .filter(|paths| !paths.is_empty() && paths.iter().all(|p| p.is_absolute()))
        {
            self.add_attachment_paths(room, paths);
            return true;
        }
        // Windows : gpui fournit directement les chemins de CF_HDROP.
        if let Some(paths) = item
            .entries()
            .iter()
            .find_map(|entry| match entry {
                ClipboardEntry::ExternalPaths(paths) => Some(paths.paths().to_vec()),
                _ => None,
            })
            .filter(|paths| !paths.is_empty() && paths.iter().all(|p| p.is_absolute()))
        {
            self.add_attachment_paths(room, paths);
            return true;
        }
        // Linux : liste `file://` lue avant l'image ou le texte (patch gpui-pre-linux).
        if let Some(paths) = item.text().as_deref().and_then(crate::composer::file_uris) {
            self.add_attachment_paths(room, paths);
            return true;
        }
        for entry in item.into_entries() {
            if let ClipboardEntry::Image(image) = entry {
                let ext = crate::composer_backend::clipboard_extension(image.format);
                let mut file = DraftFile::placeholder(
                    self.user_id().into(),
                    PathBuf::from(format!("{}.{ext}", t("gpui.clipboardImage"))),
                );
                file.owned = true;
                file.path = self
                    .backend
                    .directory
                    .join("drafts")
                    .join(format!("{}.{ext}", file.id));
                self.queue_attachment(&room, file, Some(image));
                self.persist();
                return true;
            }
        }
        false
    }

    pub(super) fn render_pending_files(&self, cx: &mut Context<Self>) -> AnyElement {
        let files = self.active_draft_files();
        let error = self
            .preferences
            .active_room
            .as_ref()
            .and_then(|r| self.files.errors.get(r));
        let mut view = div()
            .id("pending-files")
            .relative()
            .max_h(px(180.))
            .overflow_y_scroll()
            .flex_shrink_0();
        if let Some(error) = error {
            view = view.child(
                div()
                    .px_3()
                    .pt_2()
                    .text_size(px(12.))
                    .text_color(self.palette.error)
                    .line_clamp(2)
                    .child(error.clone()),
            );
        }
        if files.is_empty() {
            return view.into_any_element();
        }
        let mut cards = div().p(px(12.)).pb(px(4.)).flex().flex_wrap().gap(px(8.));
        for file in files {
            let stage = self.files.stages.get(&file.id).unwrap_or(&FileStage::Ready);
            let busy = matches!(
                stage,
                FileStage::Sending | FileStage::Preparing | FileStage::Compressing(_)
            );
            let mut image = div()
                .size(px(48.))
                .flex_shrink_0()
                .rounded(px(12.))
                .bg(self.palette.highest)
                .flex()
                .items_center()
                .justify_center();
            if let Some(preview) = self.files.previews.get(&file.id) {
                image = image.child(
                    img(preview.clone())
                        .size(px(48.))
                        .flex_shrink_0()
                        .object_fit(ObjectFit::Cover)
                        .rounded(px(12.)),
                );
            } else {
                image = image.child(
                    Icon::new(if file.mime.starts_with("video/") {
                        IconName::Video
                    } else {
                        IconName::Paperclip
                    })
                    .size(px(24.)),
                );
            }
            let failed = matches!(stage, FileStage::Error(_));
            let status = match stage {
                FileStage::Preparing => t("gpui.attachmentPreparing").into(),
                FileStage::Compressing(percent) => {
                    t_args("gpui.attachmentCompressing", &[("percent", percent.to_string())]).into()
                }
                FileStage::Sending => t("gpui.attachmentSending").into(),
                FileStage::Error(error) => error.clone(),
                FileStage::Ready => super::chat::format_bytes(file.size),
            };
            let mut meta = div()
                .min_w_0()
                .flex_1()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(self.palette.text)
                        .truncate()
                        .child(file.name.clone()),
                )
                .child(
                    div()
                        .text_size(px(10.))
                        .text_color(if failed {
                            self.palette.error
                        } else {
                            self.palette.outline
                        })
                        // Une erreur se lit en entier : elle passe à la ligne
                        // (trois au plus) au lieu d'être coupée.
                        .when(failed, |d| d.line_clamp(3))
                        .when(!failed, |d| d.truncate())
                        .child(status),
                );
            if matches!(stage, FileStage::Error(_)) {
                // Trop lourd mais compressible : l'action principale est de
                // compresser ; ce qu'on y perd est dit sous le bouton.
                let compression = self.files.oversize.get(&file.id).and_then(|o| o.compression);
                if let Some(compression) = compression {
                    meta = meta
                        .child(
                            self.control(
                                SharedString::from(format!("compress-attachment-{}", file.id)),
                                UiAction::CompressAttachment(file.id.clone()),
                                cx,
                            )
                            .text_size(px(10.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(self.palette.accent)
                            .justify_start()
                            .relative()
                            .child(t("gpui.attachmentCompress"))
                            .child(
                                self.record_bounds(&format!("compress-attachment-{}", file.id)),
                            ),
                        )
                        .child(
                            div()
                                .text_size(px(10.))
                                .text_color(self.palette.outline)
                                .child(t(match compression {
                                    Compression::Video => "gpui.attachmentCompressVideo",
                                    Compression::Image => "gpui.attachmentCompressImage",
                                    Compression::Archive => "gpui.attachmentCompressArchive",
                                })),
                        );
                } else {
                    meta = meta.child(
                        self.control(
                            SharedString::from(format!("retry-attachment-{}", file.id)),
                            UiAction::RetryAttachment(file.id.clone()),
                            cx,
                        )
                        .text_size(px(10.))
                        .text_color(self.palette.accent)
                        .justify_start()
                        .relative()
                        .child(t("gpui.attachmentCheckAgain"))
                        .child(self.record_bounds(&format!("retry-attachment-{}", file.id))),
                    );
                }
            }
            image = image
                .relative()
                .overflow_hidden()
                .child(self.record_bounds(&format!("draft-thumbnail-{}", file.id)));
            meta = meta
                .relative()
                .child(self.record_bounds(&format!("draft-meta-{}", file.id)));
            let card = div()
                .id(SharedString::from(format!("pending-file-{}", file.id)))
                .relative()
                .w(px(if failed { 280. } else { 208. }))
                .min_h(px(64.))
                .p(px(8.))
                .rounded(px(16.))
                .bg(self.palette.surface)
                .flex()
                .items_center()
                .gap(px(10.))
                .child(image)
                .child(meta)
                .child(
                    self.control(
                        SharedString::from(format!("remove-attachment-{}", file.id)),
                        if busy && matches!(stage, FileStage::Sending) {
                            UiAction::Noop
                        } else {
                            UiAction::RemoveAttachment(file.id.clone())
                        },
                        cx,
                    )
                    .absolute()
                    .top(px(-4.))
                    .right(px(-4.))
                    .size(px(20.))
                    .rounded_full()
                    .bg(self.palette.highest)
                    .child(Icon::new(IconName::X).size(px(14.)))
                    .child(self.record_bounds(&format!("remove-attachment-{}", file.id))),
                )
                .child(self.record_bounds(&format!("pending-file-{}", file.id)));
            cards = cards.child(card);
        }
        self.with_scrollbar("pending-files", ScrollbarAxis::Vertical, view.child(cards))
            .child(self.record_bounds("pending-files"))
            .into_any_element()
    }
}
