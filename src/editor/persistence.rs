//! Document save operations.
//!
//! Rendered mode serializes the semantic block tree back to normalized
//! Markdown. Source mode writes the raw source buffer directly so literal
//! delimiters are preserved.

use std::fs;
use std::path::{Path, PathBuf};

use gpui::*;

use super::{CrossBlockSelection, Editor};
use crate::i18n::I18nManager;

/// Counts the longest consecutive run of a marker character, or zero if absent.
fn longest_marker_run(text: &str, marker: char) -> usize {
    let mut longest = 0usize;
    let mut current = 0usize;

    for ch in text.chars() {
        if ch == marker {
            current += 1;
            longest = longest.max(current);
        } else {
            current = 0;
        }
    }

    longest
}

/// Uses triple backticks unless content requires a longer, tilde-based fence.
pub(super) fn safe_code_fence(content: &str) -> String {
    let longest_backticks = longest_marker_run(content, '`');
    if longest_backticks < 3 {
        return "```".to_string();
    }

    let longest_tildes = longest_marker_run(content, '~');
    "~".repeat(longest_tildes.max(2) + 1)
}

/// Also forces a tilde fence when the info string contains a backtick.
pub(super) fn safe_code_fence_with_info(content: &str, info: Option<&str>) -> String {
    if info.is_some_and(|info| info.contains('`')) {
        let longest_tildes = longest_marker_run(content, '~');
        return "~".repeat(longest_tildes.max(2) + 1);
    }

    safe_code_fence(content)
}

impl Editor {
    /// Returns literal source in source mode and canonical tree Markdown otherwise.
    pub(super) fn serialized_document_text(&self, cx: &App) -> String {
        if self.view_mode == super::ViewMode::Source {
            self.document.raw_source_text(cx)
        } else {
            self.document.markdown_text(cx)
        }
    }

    /// Suggests the current file's directory/name, or `untitled.md` in the working directory.
    pub(super) fn save_dialog_defaults(&self) -> (PathBuf, Option<String>) {
        if let Some(path) = self.file_path.as_ref() {
            let directory = path
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
            let suggested_name = path
                .file_name()
                .map(|name| name.to_string_lossy().to_string());
            (directory, suggested_name)
        } else {
            (
                std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
                Some("untitled.md".to_string()),
            )
        }
    }

    /// Records the saved path, clears dirty/close state, and refreshes workspace metadata.
    /// `saved_text` is the exact serialized text written to disk when the caller has it.
    pub(super) fn apply_successful_save(
        &mut self,
        path: PathBuf,
        saved_text: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let path_changed = self.file_path.as_ref() != Some(&path);
        self.file_path = Some(path);
        self.document_dirty = false;
        self.pending_window_edited = false;
        self.pending_window_title_refresh = true;
        self.pending_close_after_save = false;
        self.close_dialog_restore_focus = None;
        self.sync_workspace_after_document_path_change(path_changed, saved_text, cx);
        cx.notify();
    }

    /// Writes the current document synchronously; prompts on failure and returns success.
    pub(super) fn save_to_existing_path(
        &mut self,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let markdown = self.serialized_document_text(cx);
        match std::fs::write(path, &markdown) {
            Ok(_) => {
                self.apply_successful_save(path.to_path_buf(), Some(&markdown), cx);
                window.set_window_edited(false);
                true
            }
            Err(err) => {
                let detail = err.to_string();
                let strings = cx.global::<I18nManager>().strings().clone();
                let buttons = [strings.info_dialog_ok.as_str()];
                let _ = window.prompt(
                    PromptLevel::Critical,
                    &strings.save_failed_title,
                    Some(&detail),
                    &buttons,
                    cx,
                );
                false
            }
        }
    }

    /// Schedules an idle-debounced auto save. The timer only defers the request;
    /// the render pass performs the idle re-check and the actual write.
    pub(super) fn schedule_auto_save(&mut self, cx: &mut Context<Self>) {
        if self.file_path.is_none() || !crate::config::EditorSettings::auto_save(cx) {
            return;
        }

        self.auto_save_task = Some(cx.spawn(
            async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                cx.background_executor().timer(Self::AUTO_SAVE_DELAY).await;
                let _ = this.update(cx, |editor, cx| {
                    editor.auto_save_task = None;
                    editor.pending_auto_save = true;
                    cx.notify();
                });
            },
        ));
    }

    /// Serializes on the main thread, writes off the UI thread, and applies the
    /// result only when the document epoch and path still match the capture.
    /// Discarded results leave the document dirty for the next idle cycle.
    pub(super) fn fire_auto_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.auto_save_writing {
            self.schedule_auto_save(cx);
            return;
        }
        let Some(path) = self.file_path.clone() else {
            return;
        };

        let markdown = self.serialized_document_text(cx);
        let epoch = self.edit_epoch;
        self.auto_save_writing = true;
        let handle = window.window_handle();
        let weak_editor = cx.entity().downgrade();
        let write_task = cx.background_executor().spawn({
            let path = path.clone();
            let markdown = markdown.clone();
            async move { std::fs::write(&path, &markdown) }
        });
        cx.spawn(async move |_: WeakEntity<Self>, cx: &mut AsyncApp| {
            let result = write_task.await;
            let _ = cx.update_window(handle, move |_, window, cx| {
                let _ = weak_editor.update(cx, |editor, cx| {
                    editor.auto_save_writing = false;
                    if editor.edit_epoch != epoch
                        || editor.file_path.as_deref() != Some(path.as_path())
                    {
                        return;
                    }
                    match result {
                        Ok(_) => {
                            editor.apply_successful_save(path, Some(&markdown), cx);
                            window.set_window_edited(false);
                        }
                        Err(err) => {
                            let detail = err.to_string();
                            let strings = cx.global::<I18nManager>().strings().clone();
                            let buttons = [strings.info_dialog_ok.as_str()];
                            let _ = window.prompt(
                                PromptLevel::Critical,
                                &strings.save_failed_title,
                                Some(&detail),
                                &buttons,
                                cx,
                            );
                        }
                    }
                });
            });
        })
        .detach();
    }

    /// Debounces watcher events for the open document into one reload pass.
    pub(crate) fn on_open_file_changed(&mut self, cx: &mut Context<Self>) {
        if self.document_dirty || self.external_reload_task.is_some() {
            return; // Unsaved edits win; a reload pass is already pending otherwise.
        }
        self.external_reload_task = Some(cx.spawn(
            async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                cx.background_executor()
                    .timer(Self::EXTERNAL_RELOAD_DEBOUNCE)
                    .await;
                let _ = this.update(cx, |editor, cx| {
                    editor.external_reload_task = None;
                    editor.reload_from_external_change(cx);
                });
            },
        ));
    }

    /// Reloads the document from disk when its content differs, splicing the
    /// changed middle region through the cross-block edit pipeline so undo,
    /// auto save, and rendering see a single transaction.
    fn reload_from_external_change(&mut self, cx: &mut Context<Self>) {
        if self.document_dirty {
            return;
        }
        let Some(path) = self.file_path.clone() else {
            return;
        };
        let Ok(new_text) = fs::read_to_string(&path) else {
            return; // Deleted externally: keep the in-memory document.
        };
        let old_text = self.current_document_source(cx);
        if old_text == new_text {
            return; // Our own save echoed back through the watcher.
        }

        // Trim the shared prefix and suffix; only the middle region differs.
        let shared_prefix = old_text
            .as_bytes()
            .iter()
            .zip(new_text.as_bytes())
            .take_while(|(old, new)| old == new)
            .count();
        let mut prefix = shared_prefix.min(old_text.len()).min(new_text.len());
        while prefix > 0 && !old_text.is_char_boundary(prefix) {
            prefix -= 1;
        }
        let old_rest = &old_text[prefix..];
        let new_rest = &new_text[prefix..];
        let mut suffix = 0usize;
        while suffix < old_rest.len()
            && suffix < new_rest.len()
            && old_rest.as_bytes()[old_rest.len() - 1 - suffix]
                == new_rest.as_bytes()[new_rest.len() - 1 - suffix]
        {
            suffix += 1;
        }
        while suffix > 0
            && (!old_text.is_char_boundary(old_text.len() - suffix)
                || !new_text.is_char_boundary(new_text.len() - suffix))
        {
            suffix -= 1;
        }
        let old_range = prefix..(old_text.len() - suffix);
        let middle = new_text[prefix..new_text.len() - suffix].to_string();

        let mappings = self.build_source_target_mappings(cx);
        let start_endpoint = self.endpoint_for_source_offset(old_range.start, &mappings, cx);
        let end_endpoint = self.endpoint_for_source_offset(old_range.end, &mappings, cx);
        let (Some(start_endpoint), Some(end_endpoint)) = (start_endpoint, end_endpoint) else {
            return;
        };
        self.cross_block_selection = Some(CrossBlockSelection {
            anchor: start_endpoint,
            focus: end_endpoint,
        });
        self.replace_cross_block_selection_with_text(
            &middle,
            None,
            false,
            crate::components::UndoCaptureKind::NonCoalescible,
            cx,
        );
        self.sync_workspace_models(cx);

        // When the spliced source equals the file content the document is
        // effectively saved: clear the dirty state and cancel the queued
        // auto save instead of writing identical bytes back.
        let serialized = self.current_document_source(cx);
        if serialized == new_text {
            self.document_dirty = false;
            self.pending_window_edited = false;
            self.pending_window_title_refresh = true;
            self.auto_save_task = None;
            cx.notify();
        }
    }

    /// Captures document text before prompting, then writes it to the chosen path.
    /// Cancellation or failure aborts an outstanding close-after-save request.
    fn save_document_via_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let markdown = self.serialized_document_text(cx);
        let (default_dir, suggested_name) = self.save_dialog_defaults();
        let prompt = cx.prompt_for_new_path(&default_dir, suggested_name.as_deref());
        let weak_editor = cx.entity().downgrade();
        let weak_editor_for_cancel = weak_editor.clone();
        let weak_editor_for_error = weak_editor.clone();
        let weak_editor_for_write_error = weak_editor.clone();
        let window_handle = window.window_handle();
        let should_close_after_save = self.pending_close_after_save;

        cx.spawn(async move |_this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut path = match prompt.await {
                Ok(Ok(Some(path))) => path,
                Ok(Ok(None)) | Err(_) => {
                    if should_close_after_save {
                        let _ = weak_editor_for_cancel
                            .update(cx, |this, cx| this.abort_pending_close_after_save(cx));
                    }
                    return;
                }
                Ok(Err(err)) => {
                    if should_close_after_save {
                        let _ = weak_editor_for_error
                            .update(cx, |this, cx| this.abort_pending_close_after_save(cx));
                    }
                    let detail = err.to_string();
                    let _ = cx.update_window(
                        window_handle,
                        move |_view: AnyView, window: &mut Window, cx: &mut App| {
                            let strings = cx.global::<I18nManager>().strings().clone();
                            let buttons = [strings.info_dialog_ok.as_str()];
                            let _ = window.prompt(
                                PromptLevel::Critical,
                                &strings.save_failed_title,
                                Some(&detail),
                                &buttons,
                                cx,
                            );
                        },
                    );
                    return;
                }
            };

            if path.extension().is_none() {
                path.set_extension("md");
            }

            if let Err(err) = std::fs::write(&path, &markdown) {
                if should_close_after_save {
                    let _ = weak_editor_for_write_error
                        .update(cx, |this, cx| this.abort_pending_close_after_save(cx));
                }
                let detail = err.to_string();
                let _ = cx.update_window(
                    window_handle,
                    move |_view: AnyView, window: &mut Window, cx: &mut App| {
                        let strings = cx.global::<I18nManager>().strings().clone();
                        let buttons = [strings.info_dialog_ok.as_str()];
                        let _ = window.prompt(
                            PromptLevel::Critical,
                            &strings.save_failed_title,
                            Some(&detail),
                            &buttons,
                            cx,
                        );
                    },
                );
                return;
            }

            let path_for_state = path.clone();
            let _ = weak_editor.update(cx, move |this, cx| {
                this.apply_successful_save(path_for_state, None, cx);
            });
            let _ = cx.update_window(
                window_handle,
                move |_view: AnyView, window: &mut Window, _cx: &mut App| {
                    window.set_window_edited(false);
                    if should_close_after_save {
                        window.remove_window();
                    }
                },
            );
        })
        .detach();
    }

    /// Saves to the current path or prompts for one, honoring close-after-save state.
    pub(crate) fn save_document(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(path) = self.file_path.clone() {
            let should_close_after_save = self.pending_close_after_save;
            if self.save_to_existing_path(&path, window, cx) {
                if should_close_after_save {
                    window.remove_window();
                }
            } else if should_close_after_save {
                self.abort_pending_close_after_save(cx);
            }
            return;
        }

        self.save_document_via_prompt(window, cx);
    }

    /// Prompts for a destination even when the document already has a path.
    pub(crate) fn save_document_as(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_document_via_prompt(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::{safe_code_fence, safe_code_fence_with_info};

    #[test]
    fn safe_code_fence_is_longer_than_any_inner_backtick_run() {
        assert_eq!(safe_code_fence("plain code"), "```");
        assert_eq!(safe_code_fence("```\ncode"), "~~~");
        assert_eq!(safe_code_fence("value = `````"), "~~~");
        assert_eq!(safe_code_fence("```\n~~~"), "~~~~");
    }

    #[test]
    fn safe_code_fence_with_info_uses_tildes_when_info_contains_backticks() {
        assert_eq!(
            safe_code_fence_with_info("plain code", Some("we`rd")),
            "~~~"
        );
        assert_eq!(
            safe_code_fence_with_info("plain\n~~~\ncode", Some("we`rd")),
            "~~~~"
        );
        assert_eq!(safe_code_fence_with_info("plain code", Some("rust")), "```");
    }
}
