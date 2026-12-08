use std::time::Duration;

use craterun_core::{
    DefaultMode, DoctorCheck, ErrorGuidance, Locale, LogLine, LogStream, Project, RunRecord,
    RunStatus, SandboxStatus, Snippet, TrustLevel, now_utc,
};
use craterun_i18n::tr;
use gpui::{
    ClipboardItem, Context, Entity, FocusHandle, Focusable, KeyBinding, KeyDownEvent,
    UniformListScrollHandle, Window, actions, prelude::*,
};
use serde_json::json;

use crate::components::text_input::{TextInput, TextInputEvent, UiAppearance};
use crate::components::ui::{ToastNotice, ToastTone};
use crate::ipc_client::{
    ConfigValidatePayload, FsReadPayload, FsSearchMatch, FsTreeEntry, IpcCallError,
    ProjectWorkspaceData, RunPreviewPayload, SnippetDetailPayload, UpdateCheckPayload,
    change_trust_via_ui, check_updates, create_fs_entry, create_snippet, delete_fs_entry,
    fetch_project_workspace, fetch_snapshot, get_ai_config, get_setting, get_snippet_detail,
    git_commit, git_pull, import_project, list_fs_tree, list_snippets, open_in_external_editor,
    read_fs_file, read_run_logs, remove_project, request_run_preview, run_doctor_checks,
    save_ai_config, search_fs, set_secret, set_setting, shutdown_daemon, start_run_with_preview,
    stop_run, validate_toml, write_fs_file,
};
use crate::syntax::{detect_language, try_format_lines};
use crate::theme::{TextScale, ThemeMode};
use crate::validation::{RepoTargetKind, format_redacted_doctor_report, preview_repo_input};

actions!(
    craterun_app,
    [
        OpenPalette,
        OpenShortcuts,
        TriggerPreviewRun,
        CloseModal,
        FocusNext,
        FocusPrev,
        CopySelection,
        SaveActive,
        EditorUndo,
        EditorRedo,
    ]
);

pub fn bind_app_keys(cx: &mut gpui::App) {
    cx.bind_keys(app_key_bindings());
}

pub fn app_key_bindings() -> Vec<KeyBinding> {
    let app_ctx = Some("CrateRunApp");
    vec![
        KeyBinding::new("ctrl-k", OpenPalette, app_ctx),
        KeyBinding::new("cmd-k", OpenPalette, app_ctx),
        KeyBinding::new("ctrl-/", OpenShortcuts, app_ctx),
        KeyBinding::new("cmd-/", OpenShortcuts, app_ctx),
        KeyBinding::new("ctrl-enter", TriggerPreviewRun, app_ctx),
        KeyBinding::new("cmd-enter", TriggerPreviewRun, app_ctx),
        KeyBinding::new("escape", CloseModal, app_ctx),
        KeyBinding::new("tab", FocusNext, app_ctx),
        KeyBinding::new("shift-tab", FocusPrev, app_ctx),
        KeyBinding::new("ctrl-c", CopySelection, app_ctx),
        KeyBinding::new("cmd-c", CopySelection, app_ctx),
        KeyBinding::new("ctrl-s", SaveActive, app_ctx),
        KeyBinding::new("cmd-s", SaveActive, app_ctx),
        KeyBinding::new("ctrl-z", EditorUndo, app_ctx),
        KeyBinding::new("cmd-z", EditorUndo, app_ctx),
        KeyBinding::new("ctrl-y", EditorRedo, app_ctx),
        KeyBinding::new("cmd-y", EditorRedo, app_ctx),
        KeyBinding::new("ctrl-shift-z", EditorRedo, app_ctx),
        KeyBinding::new("cmd-shift-z", EditorRedo, app_ctx),
    ]
}

const MAX_DOC_UNDO: usize = 200;

#[derive(Debug, Clone)]
pub struct EditorDocSnapshot {
    pub lines: Vec<String>,
    pub selected_line: usize,
    pub cursor: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Library,
    Project,
    Snippets,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibraryFilter {
    All,
    Trusted,
    Untrusted,
    Running,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectTab {
    Terminal,
    Files,
    Config,
    Secrets,
    Docs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogFilter {
    All,
    Stdout,
    Stderr,
    App,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrustDialogChoice {
    Sandbox,
    ReadOnly,
    Host,
    Block,
    Untrust,
}

#[derive(Debug, Clone)]
pub enum ConfirmAction {
    RemoveProject { project_id: String, name: String },
    DeleteFile { project_id: String, path: String },
    ShutdownDaemon,
}

#[derive(Debug, Clone)]
pub enum ModalKind {
    ImportRepo,
    TrustDecision {
        project_id: String,
        choice: Option<TrustDialogChoice>,
    },
    RunPreview {
        project_id: String,
        mode: String,
        loading: bool,
        preview: Option<RunPreviewPayload>,
        error: Option<IpcCallError>,
        show_all_findings: bool,
    },
    Onboarding {
        step: u8,
    },
    CommandPalette {
        selected_index: usize,
    },
    Shortcuts,
    Confirm(ConfirmAction),
    ErrorDetail {
        summary: String,
        detail: String,
    },
}

pub struct CrateRunApp {
    pub focus_handle: FocusHandle,
    pub locale: Locale,
    pub theme: ThemeMode,
    pub text_scale: TextScale,
    pub reduced_motion: bool,
    pub screen: Screen,
    pub sidebar_collapsed: bool,

    // Daemon snapshot state
    pub loading_library: bool,
    pub daemon_connected: bool,
    pub daemon_error: Option<IpcCallError>,
    pub show_error_detail: bool,
    pub sandbox: Option<SandboxStatus>,
    pub projects: Vec<Project>,
    pub running_run_ids: Vec<String>,
    pub active_runs: Vec<RunRecord>,

    // Library filters
    pub library_filter: LibraryFilter,
    pub library_search_input: Entity<TextInput>,
    pub filtered_project_indices: Vec<usize>,

    // Active project workspace state
    pub active_project_id: Option<String>,
    pub active_project_tab: ProjectTab,
    pub workspace: Option<ProjectWorkspaceData>,
    pub loading_workspace: bool,

    // Console log state
    pub log_filter: LogFilter,
    pub log_search_input: Entity<TextInput>,
    pub log_show_timestamps: bool,
    pub log_paused: bool,
    pub log_full_width: bool,
    pub log_copy_warning: bool,
    pub log_lines: Vec<LogLine>,
    pub log_next_seq: u64,
    pub log_guidance: Vec<ErrorGuidance>,
    pub filtered_log_indices: Vec<usize>,
    pub console_scroll: UniformListScrollHandle,
    pub log_selection_anchor: Option<usize>,
    pub log_selection_end: Option<usize>,
    pub log_dragging_selection: bool,

    // Files & lightweight editor state
    pub fs_current_dir: String,
    pub fs_entries: Vec<FsTreeEntry>,
    pub fs_search_input: Entity<TextInput>,
    pub fs_search_results: Vec<FsSearchMatch>,
    pub fs_show_new_entry: bool,
    pub fs_new_entry_input: Entity<TextInput>,
    pub fs_selected_file: Option<FsReadPayload>,
    pub fs_editing: bool,
    pub fs_editor_lines: Vec<String>,
    pub fs_editor_selected_line: usize,
    pub fs_line_input: Entity<TextInput>,
    pub fs_confirm_exec_save: bool,
    pub fs_undo_stack: Vec<EditorDocSnapshot>,
    pub fs_redo_stack: Vec<EditorDocSnapshot>,
    pub fs_read_sel_anchor: Option<usize>,
    pub fs_read_sel_end: Option<usize>,
    pub fs_read_dragging: bool,
    pub git_commit_input: Entity<TextInput>,

    // Run config editor state
    pub config_lines: Vec<String>,
    pub config_selected_line: usize,
    pub config_line_input: Entity<TextInput>,
    pub config_validation: Option<ConfigValidatePayload>,
    pub config_undo_stack: Vec<EditorDocSnapshot>,
    pub config_redo_stack: Vec<EditorDocSnapshot>,

    // Secrets form (value input is masked and cleared immediately after secret.set)
    pub secret_name_input: Entity<TextInput>,
    pub secret_value_input: Entity<TextInput>,

    // Snippets screen state
    pub snippets: Vec<Snippet>,
    pub snippet_search_input: Entity<TextInput>,
    pub selected_snippet: Option<SnippetDetailPayload>,
    pub snippet_creating: bool,
    pub snippet_name_input: Entity<TextInput>,
    pub snippet_lang_input: Entity<TextInput>,
    pub snippet_desc_input: Entity<TextInput>,
    pub snippet_body_input: Entity<TextInput>,

    // Settings & Doctor state
    pub doctor_checks: Vec<DoctorCheck>,
    pub loading_doctor: bool,
    pub doctor_last_run: Option<String>,
    pub external_editor: String,
    pub external_editor_input: Entity<TextInput>,
    pub update_check_enabled: bool,
    pub update_result: Option<UpdateCheckPayload>,
    pub show_advanced_settings: bool,
    pub adv_deps_enabled: bool,
    pub adv_plugins_enabled: bool,
    pub adv_ai_enabled: bool,
    pub ai_protocol: String,
    pub ai_endpoint_input: Entity<TextInput>,
    pub ai_model_input: Entity<TextInput>,
    pub ai_api_key_input: Entity<TextInput>,
    pub ai_has_api_key: bool,
    pub ai_url_warning: Option<String>,

    // Dialogs & transient feedback
    pub modal: Option<ModalKind>,
    pub import_url_input: Entity<TextInput>,
    pub import_name_input: Entity<TextInput>,
    pub import_in_progress: bool,
    pub import_error: Option<String>,
    pub palette_input: Entity<TextInput>,
    pub toasts: Vec<ToastNotice>,
    pub next_toast_id: u64,
}

impl Focusable for CrateRunApp {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl CrateRunApp {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        window.focus(&focus_handle);

        let locale = Locale::Id;
        let theme = ThemeMode::Dark;
        let text_scale = TextScale::Normal;
        cx.set_global(UiAppearance {
            theme,
            scale: text_scale,
        });

        let library_search_input =
            cx.new(|cx| TextInput::new(tr(locale, "library.search_placeholder"), false, false, cx));
        let log_search_input =
            cx.new(|cx| TextInput::new(tr(locale, "console.search_placeholder"), false, false, cx));
        let fs_search_input =
            cx.new(|cx| TextInput::new(tr(locale, "files.search_placeholder"), false, false, cx));
        let fs_new_entry_input =
            cx.new(|cx| TextInput::new(tr(locale, "files.new_file_placeholder"), false, true, cx));
        let fs_line_input = cx.new(|cx| {
            TextInput::new("", false, true, cx)
                .with_inline(true)
                .with_code_mode(true)
                .with_delegate_undo(true)
        });
        let git_commit_input = cx
            .new(|cx| TextInput::new(tr(locale, "files.git_commit_placeholder"), false, false, cx));
        let config_line_input = cx.new(|cx| {
            TextInput::new("", false, true, cx)
                .with_inline(true)
                .with_code_mode(true)
                .with_delegate_undo(true)
        });
        let secret_name_input =
            cx.new(|cx| TextInput::new(tr(locale, "secrets.name_placeholder"), false, true, cx));
        let secret_value_input =
            cx.new(|cx| TextInput::new(tr(locale, "secrets.value_placeholder"), true, true, cx));
        let snippet_search_input = cx
            .new(|cx| TextInput::new(tr(locale, "snippets.search_placeholder"), false, false, cx));
        let snippet_name_input =
            cx.new(|cx| TextInput::new(tr(locale, "snippets.name_placeholder"), false, true, cx));
        let snippet_lang_input =
            cx.new(|cx| TextInput::new(tr(locale, "snippets.lang_placeholder"), false, true, cx));
        let snippet_desc_input =
            cx.new(|cx| TextInput::new(tr(locale, "snippets.desc_placeholder"), false, false, cx));
        let snippet_body_input = cx.new(|cx| {
            TextInput::new(tr(locale, "snippets.body_placeholder"), false, true, cx)
                .with_code_mode(true)
        });
        let external_editor_input =
            cx.new(|cx| TextInput::new(tr(locale, "settings.editor.placeholder"), false, true, cx));
        let import_url_input =
            cx.new(|cx| TextInput::new(tr(locale, "import.url_placeholder"), false, true, cx));
        let import_name_input =
            cx.new(|cx| TextInput::new(tr(locale, "import.name_placeholder"), false, false, cx));
        let ai_endpoint_input = cx.new(|cx| {
            TextInput::new(
                tr(locale, "settings.ai.endpoint_placeholder"),
                false,
                true,
                cx,
            )
        });
        let ai_model_input = cx
            .new(|cx| TextInput::new(tr(locale, "settings.ai.model_placeholder"), false, true, cx));
        let ai_api_key_input = cx.new(|cx| {
            TextInput::new(
                tr(locale, "settings.ai.api_key_placeholder"),
                true,
                true,
                cx,
            )
        });
        let palette_input =
            cx.new(|cx| TextInput::new(tr(locale, "palette.placeholder"), false, false, cx));

        // Subscribe inputs to react immediately without manual refresh clicks.
        cx.subscribe(&library_search_input, |this, _, ev, cx| {
            if matches!(ev, TextInputEvent::Changed(_)) {
                this.rebuild_project_filter(cx);
                cx.notify();
            }
        })
        .detach();
        cx.subscribe(&log_search_input, |this, _, ev, cx| {
            if matches!(ev, TextInputEvent::Changed(_)) {
                this.rebuild_log_filter(cx);
                cx.notify();
            }
        })
        .detach();
        cx.subscribe(&fs_line_input, |this, _, ev, cx| match ev {
            TextInputEvent::Changed(text) => {
                let idx = this.fs_editor_selected_line;
                if this.fs_editor_lines.get(idx).is_some_and(|cur| cur != text) {
                    let pre_cursor = this.fs_line_input.read(cx).pre_edit_cursor_byte_offset();
                    this.push_fs_undo_snapshot_at(pre_cursor);
                    if let Some(line) = this.fs_editor_lines.get_mut(idx) {
                        *line = text.clone();
                    }
                }
                cx.notify();
            }
            TextInputEvent::Submitted => {
                let idx = this.fs_editor_selected_line;
                if idx < this.fs_editor_lines.len() {
                    this.push_fs_undo_snapshot(cx);
                    let cursor = this.fs_line_input.read(cx).cursor_byte_offset();
                    let cur = this.fs_editor_lines[idx].clone();
                    let split_at = cursor.min(cur.len());
                    let (left, right) = cur.split_at(split_at);
                    let indent = leading_whitespace(left);
                    let indent_len = indent.len();
                    let left_str = left.to_string();
                    let right_str = format!("{indent}{right}");
                    this.fs_editor_lines[idx] = left_str;
                    let next = idx + 1;
                    this.fs_editor_lines.insert(next, right_str.clone());
                    this.fs_editor_selected_line = next;
                    this.fs_line_input.update(cx, |i, cx| {
                        i.set_value_with_cursor_silent(right_str, indent_len, cx)
                    });
                    cx.notify();
                }
            }
            TextInputEvent::MoveUp => {
                if this.fs_editor_selected_line > 0 {
                    this.select_fs_editor_line(this.fs_editor_selected_line - 1, cx);
                }
            }
            TextInputEvent::MoveDown => {
                if this.fs_editor_selected_line + 1 < this.fs_editor_lines.len() {
                    this.select_fs_editor_line(this.fs_editor_selected_line + 1, cx);
                }
            }
            TextInputEvent::BackspaceAtStart => {
                let idx = this.fs_editor_selected_line;
                if idx > 0 && idx < this.fs_editor_lines.len() {
                    this.push_fs_undo_snapshot(cx);
                    let tail = this.fs_editor_lines.remove(idx);
                    let prev_idx = idx - 1;
                    let join_pos = this.fs_editor_lines[prev_idx].len();
                    this.fs_editor_lines[prev_idx].push_str(&tail);
                    let merged = this.fs_editor_lines[prev_idx].clone();
                    this.fs_editor_selected_line = prev_idx;
                    this.fs_line_input.update(cx, |i, cx| {
                        i.set_value_with_cursor_silent(merged, join_pos, cx)
                    });
                    cx.notify();
                }
            }
            TextInputEvent::UndoRequested => {
                this.undo_fs_editor(cx);
            }
            TextInputEvent::RedoRequested => {
                this.redo_fs_editor(cx);
            }
            TextInputEvent::SaveRequested => {
                this.save_active_file(cx);
            }
            TextInputEvent::PasteMultiline(raw) => {
                this.paste_multiline_into_fs(raw, cx);
            }
        })
        .detach();
        cx.subscribe(&config_line_input, |this, _, ev, cx| match ev {
            TextInputEvent::Changed(text) => {
                let idx = this.config_selected_line;
                if this.config_lines.get(idx).is_some_and(|cur| cur != text) {
                    let pre_cursor = this
                        .config_line_input
                        .read(cx)
                        .pre_edit_cursor_byte_offset();
                    this.push_config_undo_snapshot_at(pre_cursor);
                    if let Some(line) = this.config_lines.get_mut(idx) {
                        *line = text.clone();
                    }
                }
                cx.notify();
            }
            TextInputEvent::Submitted => {
                let idx = this.config_selected_line;
                if idx < this.config_lines.len() {
                    this.push_config_undo_snapshot(cx);
                    let cursor = this.config_line_input.read(cx).cursor_byte_offset();
                    let cur = this.config_lines[idx].clone();
                    let split_at = cursor.min(cur.len());
                    let (left, right) = cur.split_at(split_at);
                    let indent = leading_whitespace(left);
                    let indent_len = indent.len();
                    let left_str = left.to_string();
                    let right_str = format!("{indent}{right}");
                    this.config_lines[idx] = left_str;
                    let next = idx + 1;
                    this.config_lines.insert(next, right_str.clone());
                    this.config_selected_line = next;
                    this.config_line_input.update(cx, |i, cx| {
                        i.set_value_with_cursor_silent(right_str, indent_len, cx)
                    });
                    cx.notify();
                }
            }
            TextInputEvent::MoveUp => {
                if this.config_selected_line > 0 {
                    this.select_config_line(this.config_selected_line - 1, cx);
                }
            }
            TextInputEvent::MoveDown => {
                if this.config_selected_line + 1 < this.config_lines.len() {
                    this.select_config_line(this.config_selected_line + 1, cx);
                }
            }
            TextInputEvent::BackspaceAtStart => {
                let idx = this.config_selected_line;
                if idx > 0 && idx < this.config_lines.len() {
                    this.push_config_undo_snapshot(cx);
                    let tail = this.config_lines.remove(idx);
                    let prev_idx = idx - 1;
                    let join_pos = this.config_lines[prev_idx].len();
                    this.config_lines[prev_idx].push_str(&tail);
                    let merged = this.config_lines[prev_idx].clone();
                    this.config_selected_line = prev_idx;
                    this.config_line_input.update(cx, |i, cx| {
                        i.set_value_with_cursor_silent(merged, join_pos, cx)
                    });
                    cx.notify();
                }
            }
            TextInputEvent::UndoRequested => {
                this.undo_config_editor(cx);
            }
            TextInputEvent::RedoRequested => {
                this.redo_config_editor(cx);
            }
            TextInputEvent::SaveRequested => {
                this.trigger_save_toml(cx);
            }
            TextInputEvent::PasteMultiline(raw) => {
                this.paste_multiline_into_config(raw, cx);
            }
        })
        .detach();
        cx.subscribe(&fs_search_input, |this, _, ev, cx| {
            if matches!(ev, TextInputEvent::Submitted) {
                this.trigger_fs_search(cx);
            }
        })
        .detach();
        cx.subscribe(&fs_new_entry_input, |this, _, ev, cx| {
            if matches!(ev, TextInputEvent::Submitted) {
                let raw = this.fs_new_entry_input.read(cx).value().trim().to_string();
                let kind = if raw.ends_with('/') { "dir" } else { "file" };
                this.create_new_fs_entry(kind, cx);
            }
        })
        .detach();
        cx.subscribe(&snippet_search_input, |this, _, ev, cx| {
            if matches!(ev, TextInputEvent::Changed(_) | TextInputEvent::Submitted) {
                this.reload_snippets(cx);
            }
        })
        .detach();
        cx.subscribe(&import_url_input, |this, _, ev, cx| match ev {
            TextInputEvent::Changed(_) => {
                this.import_error = None;
                cx.notify();
            }
            TextInputEvent::Submitted => {
                this.submit_import_repo(cx);
            }
            _ => {}
        })
        .detach();
        cx.subscribe(&palette_input, |this, _, ev, cx| match ev {
            TextInputEvent::Changed(_) => {
                if let Some(ModalKind::CommandPalette { selected_index }) = &mut this.modal {
                    *selected_index = 0;
                }
                cx.notify();
            }
            TextInputEvent::MoveDown => {
                let len = this.palette_items(cx).len();
                if len > 0
                    && let Some(ModalKind::CommandPalette { selected_index }) = &mut this.modal
                {
                    *selected_index = (*selected_index + 1) % len;
                    cx.notify();
                }
            }
            TextInputEvent::MoveUp => {
                let len = this.palette_items(cx).len();
                if len > 0
                    && let Some(ModalKind::CommandPalette { selected_index }) = &mut this.modal
                {
                    *selected_index = (*selected_index + len - 1) % len;
                    cx.notify();
                }
            }
            TextInputEvent::Submitted => {
                this.execute_selected_palette_action(cx);
            }
            _ => {}
        })
        .detach();

        let mut app = Self {
            focus_handle,
            locale,
            theme,
            text_scale,
            reduced_motion: false,
            screen: Screen::Library,
            sidebar_collapsed: false,
            loading_library: true,
            daemon_connected: false,
            daemon_error: None,
            show_error_detail: false,
            sandbox: None,
            projects: Vec::new(),
            running_run_ids: Vec::new(),
            active_runs: Vec::new(),
            library_filter: LibraryFilter::All,
            library_search_input,
            filtered_project_indices: Vec::new(),
            active_project_id: None,
            active_project_tab: ProjectTab::Terminal,
            workspace: None,
            loading_workspace: false,
            log_filter: LogFilter::All,
            log_search_input,
            log_show_timestamps: true,
            log_paused: false,
            log_full_width: false,
            log_copy_warning: false,
            log_lines: Vec::new(),
            log_next_seq: 1,
            log_guidance: Vec::new(),
            filtered_log_indices: Vec::new(),
            console_scroll: UniformListScrollHandle::new(),
            log_selection_anchor: None,
            log_selection_end: None,
            log_dragging_selection: false,
            fs_current_dir: String::new(),
            fs_entries: Vec::new(),
            fs_search_input,
            fs_search_results: Vec::new(),
            fs_show_new_entry: false,
            fs_new_entry_input,
            fs_selected_file: None,
            fs_editing: false,
            fs_editor_lines: Vec::new(),
            fs_editor_selected_line: 0,
            fs_line_input,
            fs_confirm_exec_save: false,
            fs_undo_stack: Vec::new(),
            fs_redo_stack: Vec::new(),
            fs_read_sel_anchor: None,
            fs_read_sel_end: None,
            fs_read_dragging: false,
            git_commit_input,
            config_lines: Vec::new(),
            config_selected_line: 0,
            config_line_input,
            config_validation: None,
            config_undo_stack: Vec::new(),
            config_redo_stack: Vec::new(),
            secret_name_input,
            secret_value_input,
            snippets: Vec::new(),
            snippet_search_input,
            selected_snippet: None,
            snippet_creating: false,
            snippet_name_input,
            snippet_lang_input,
            snippet_desc_input,
            snippet_body_input,
            doctor_checks: Vec::new(),
            loading_doctor: false,
            doctor_last_run: None,
            external_editor: String::new(),
            external_editor_input,
            update_check_enabled: false,
            update_result: None,
            show_advanced_settings: false,
            adv_deps_enabled: false,
            adv_plugins_enabled: false,
            adv_ai_enabled: false,
            ai_protocol: "openai_compatible".to_string(),
            ai_endpoint_input,
            ai_model_input,
            ai_api_key_input,
            ai_has_api_key: false,
            ai_url_warning: None,
            modal: None,
            import_url_input,
            import_name_input,
            import_in_progress: false,
            import_error: None,
            palette_input,
            toasts: Vec::new(),
            next_toast_id: 1,
        };

        app.load_persisted_settings(cx);
        app.refresh_snapshot(cx);
        app.start_live_poller(cx);
        app
    }

    pub fn sync_appearance_global(&self, cx: &mut Context<Self>) {
        cx.set_global(UiAppearance {
            theme: self.theme,
            scale: self.text_scale,
        });
    }

    pub fn sync_input_placeholders(&self, cx: &mut Context<Self>) {
        let loc = self.locale;
        self.library_search_input.update(cx, |i, cx| {
            i.set_placeholder(tr(loc, "library.search_placeholder"), cx)
        });
        self.log_search_input.update(cx, |i, cx| {
            i.set_placeholder(tr(loc, "console.search_placeholder"), cx)
        });
        self.fs_search_input.update(cx, |i, cx| {
            i.set_placeholder(tr(loc, "files.search_placeholder"), cx)
        });
        self.fs_new_entry_input.update(cx, |i, cx| {
            i.set_placeholder(tr(loc, "files.new_file_placeholder"), cx)
        });
        self.git_commit_input.update(cx, |i, cx| {
            i.set_placeholder(tr(loc, "files.git_commit_placeholder"), cx)
        });
        self.secret_name_input.update(cx, |i, cx| {
            i.set_placeholder(tr(loc, "secrets.name_placeholder"), cx)
        });
        self.secret_value_input.update(cx, |i, cx| {
            i.set_placeholder(tr(loc, "secrets.value_placeholder"), cx)
        });
        self.snippet_search_input.update(cx, |i, cx| {
            i.set_placeholder(tr(loc, "snippets.search_placeholder"), cx)
        });
        self.snippet_name_input.update(cx, |i, cx| {
            i.set_placeholder(tr(loc, "snippets.name_placeholder"), cx)
        });
        self.snippet_lang_input.update(cx, |i, cx| {
            i.set_placeholder(tr(loc, "snippets.lang_placeholder"), cx)
        });
        self.snippet_desc_input.update(cx, |i, cx| {
            i.set_placeholder(tr(loc, "snippets.desc_placeholder"), cx)
        });
        self.snippet_body_input.update(cx, |i, cx| {
            i.set_placeholder(tr(loc, "snippets.body_placeholder"), cx)
        });
        self.import_url_input.update(cx, |i, cx| {
            i.set_placeholder(tr(loc, "import.url_placeholder"), cx)
        });
        self.import_name_input.update(cx, |i, cx| {
            i.set_placeholder(tr(loc, "import.name_placeholder"), cx)
        });
        self.ai_endpoint_input.update(cx, |i, cx| {
            i.set_placeholder(tr(loc, "settings.ai.endpoint_placeholder"), cx)
        });
        self.ai_model_input.update(cx, |i, cx| {
            i.set_placeholder(tr(loc, "settings.ai.model_placeholder"), cx)
        });
        self.ai_api_key_input.update(cx, |i, cx| {
            i.set_placeholder(tr(loc, "settings.ai.api_key_placeholder"), cx)
        });
        self.external_editor_input.update(cx, |i, cx| {
            i.set_placeholder(tr(loc, "settings.editor.placeholder"), cx)
        });
        self.palette_input.update(cx, |i, cx| {
            i.set_placeholder(tr(loc, "palette.placeholder"), cx)
        });
    }

    pub fn push_toast(
        &mut self,
        message: impl Into<String>,
        tone: ToastTone,
        cx: &mut Context<Self>,
    ) {
        self.push_toast_with_detail(message, None, tone, cx);
    }

    pub fn push_error_toast(&mut self, err: &IpcCallError, cx: &mut Context<Self>) {
        let detail = if err.technical_detail.trim().is_empty() {
            None
        } else {
            Some(err.technical_detail.clone())
        };
        self.push_toast_with_detail(err.summary.clone(), detail, ToastTone::Error, cx);
    }

    pub fn push_toast_with_detail(
        &mut self,
        message: impl Into<String>,
        detail: Option<String>,
        tone: ToastTone,
        cx: &mut Context<Self>,
    ) {
        let id = self.next_toast_id;
        self.next_toast_id += 1;
        let ttl_secs = if detail.is_some() { 12 } else { 5 };
        self.toasts.push(ToastNotice {
            id,
            message: message.into(),
            detail,
            tone,
        });
        if self.toasts.len() > 3 {
            self.toasts.remove(0);
        }
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_secs(ttl_secs))
                .await;
            let _ = this.update(cx, |app, cx| {
                app.toasts.retain(|t| t.id != id);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn open_error_detail(&mut self, summary: String, detail: String, cx: &mut Context<Self>) {
        self.modal = Some(ModalKind::ErrorDetail { summary, detail });
        cx.notify();
    }

    pub fn dismiss_toast(&mut self, id: u64, cx: &mut Context<Self>) {
        self.toasts.retain(|t| t.id != id);
        cx.notify();
    }

    fn load_persisted_settings(&mut self, cx: &mut Context<Self>) {
        let loc = self.locale;
        cx.spawn(async move |this, cx| {
            let fetched = cx
                .background_executor()
                .spawn(async move {
                    let lang = get_setting("ui.locale", loc);
                    let theme = get_setting("ui.theme", loc);
                    let scale = get_setting("ui.text_scale", loc);
                    let motion = get_setting("ui.reduced_motion", loc);
                    let upd = get_setting("update_check_enabled", loc);
                    let onboarded = get_setting("ui.onboarding_done", loc);
                    let p2_deps = get_setting("p2.deps", loc);
                    let p2_plugins = get_setting("p2.plugins", loc);
                    let p2_ai = get_setting("p2.ai", loc);
                    let ai_cfg = get_ai_config(loc).ok();
                    let ext_editor = get_setting("ui.external_editor", loc);
                    (
                        lang, theme, scale, motion, upd, onboarded, p2_deps, p2_plugins, p2_ai,
                        ai_cfg, ext_editor,
                    )
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                if let Some(raw) = fetched.0 {
                    if raw.contains("en") {
                        app.locale = Locale::En;
                    } else if raw.contains("id") {
                        app.locale = Locale::Id;
                    }
                }
                if let Some(raw) = fetched.1 {
                    app.theme = if raw.contains("light") {
                        ThemeMode::Light
                    } else {
                        ThemeMode::Dark
                    };
                }
                if let Some(raw) = fetched.2 {
                    let trimmed = raw.trim_matches('"');
                    app.text_scale = TextScale::from_str_or_default(trimmed);
                }
                if let Some(raw) = fetched.3 {
                    app.reduced_motion = raw.trim() == "true";
                }
                if let Some(raw) = fetched.4 {
                    app.update_check_enabled = raw.trim() == "true";
                }
                if let Some(raw) = fetched.6 {
                    app.adv_deps_enabled = raw.trim() == "true";
                }
                if let Some(raw) = fetched.7 {
                    app.adv_plugins_enabled = raw.trim() == "true";
                }
                if let Some(raw) = fetched.8 {
                    app.adv_ai_enabled = raw.trim() == "true";
                }
                if let Some(ai) = fetched.9 {
                    app.ai_protocol = ai.protocol;
                    app.ai_has_api_key = ai.has_api_key;
                    let url = ai.base_url;
                    let model = ai.model;
                    app.ai_endpoint_input
                        .update(cx, |i, cx| i.set_value_silent(url, cx));
                    app.ai_model_input
                        .update(cx, |i, cx| i.set_value_silent(model, cx));
                }
                if let Some(raw) = fetched.10 {
                    let ed = raw.trim().trim_matches('"').trim().to_string();
                    app.external_editor = ed.clone();
                    app.external_editor_input
                        .update(cx, |i, cx| i.set_value_silent(ed, cx));
                }
                app.sync_appearance_global(cx);
                app.sync_input_placeholders(cx);
                if app.daemon_connected && fetched.5.is_none() && app.modal.is_none() {
                    app.modal = Some(ModalKind::Onboarding { step: 1 });
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn set_locale(&mut self, next: Locale, cx: &mut Context<Self>) {
        self.locale = next;
        self.sync_input_placeholders(cx);
        cx.notify();
        let val = match next {
            Locale::Id => "id",
            Locale::En => "en",
        };
        self.persist_setting("ui.locale", json!(val), cx);
    }

    pub fn set_theme(&mut self, next: ThemeMode, cx: &mut Context<Self>) {
        self.theme = next;
        self.sync_appearance_global(cx);
        cx.notify();
        let val = match next {
            ThemeMode::Dark => "dark",
            ThemeMode::Light => "light",
        };
        self.persist_setting("ui.theme", json!(val), cx);
    }

    pub fn set_text_scale(&mut self, next: TextScale, cx: &mut Context<Self>) {
        self.text_scale = next;
        self.sync_appearance_global(cx);
        cx.notify();
        self.persist_setting("ui.text_scale", json!(next.as_str()), cx);
    }

    pub fn toggle_reduced_motion(&mut self, cx: &mut Context<Self>) {
        self.reduced_motion = !self.reduced_motion;
        let val = self.reduced_motion;
        cx.notify();
        self.persist_setting("ui.reduced_motion", json!(val), cx);
    }

    pub fn toggle_update_check(&mut self, cx: &mut Context<Self>) {
        self.update_check_enabled = !self.update_check_enabled;
        let val = self.update_check_enabled;
        cx.notify();
        self.persist_setting("update_check_enabled", json!(val), cx);
    }

    pub fn set_external_editor(&mut self, value: String, cx: &mut Context<Self>) {
        let clean = value.trim().to_string();
        self.external_editor = clean.clone();
        self.external_editor_input
            .update(cx, |i, cx| i.set_value_silent(clean.clone(), cx));
        self.persist_setting("ui.external_editor", json!(clean), cx);
        self.push_toast(
            tr(self.locale, "settings.editor.saved"),
            ToastTone::Trusted,
            cx,
        );
    }

    pub fn persist_setting(
        &self,
        key: &'static str,
        value: serde_json::Value,
        cx: &mut Context<Self>,
    ) {
        let loc = self.locale;
        cx.background_executor()
            .spawn(async move {
                let _ = set_setting(key, value, loc);
            })
            .detach();
    }

    pub fn refresh_snapshot(&mut self, cx: &mut Context<Self>) {
        let loc = self.locale;
        cx.spawn(async move |this, cx| {
            let snap = cx
                .background_executor()
                .spawn(async move { fetch_snapshot(loc) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.loading_library = false;
                app.daemon_connected = snap.connected;
                app.daemon_error = snap.error;
                app.sandbox = snap.sandbox;
                app.projects = snap.projects;
                app.running_run_ids = snap.running_run_ids;
                app.active_runs = snap.active_runs;
                app.rebuild_project_filter(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn start_live_poller(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(1500))
                    .await;

                let poll_target = this
                    .update(cx, |app, _| {
                        let active_run_id = app.workspace.as_ref().and_then(|ws| {
                            ws.runs
                                .first()
                                .filter(|r| !r.status.is_final())
                                .map(|r| (r.id.clone(), app.log_next_seq))
                        });
                        (app.locale, app.daemon_connected, active_run_id)
                    })
                    .ok();

                let Some((loc, was_connected, active_run_target)) = poll_target else {
                    break;
                };

                if !was_connected {
                    continue;
                }

                let (snap, log_delta) = cx
                    .background_executor()
                    .spawn(async move {
                        let snap = fetch_snapshot(loc);
                        let delta = active_run_target
                            .and_then(|(rid, seq)| read_run_logs(&rid, seq, 500, loc).ok());
                        (snap, delta)
                    })
                    .await;

                let _ = this.update(cx, |app, cx| {
                    app.daemon_connected = snap.connected;
                    app.daemon_error = snap.error;
                    app.sandbox = snap.sandbox;
                    app.projects = snap.projects;
                    app.running_run_ids = snap.running_run_ids;
                    app.active_runs = snap.active_runs;
                    app.rebuild_project_filter(cx);

                    if let Some(delta) = log_delta {
                        if !delta.lines.is_empty() {
                            app.log_lines.extend(delta.lines);
                            if app.log_lines.len() > 20_000 {
                                let excess = app.log_lines.len() - 20_000;
                                app.log_lines.drain(0..excess);
                                app.log_selection_anchor = None;
                                app.log_selection_end = None;
                                app.log_dragging_selection = false;
                            }
                            app.log_next_seq = delta.next_seq;
                            if !delta.guidance.is_empty() {
                                app.log_guidance = delta.guidance;
                            }
                            app.rebuild_log_filter_inner(cx, false);
                            let selecting =
                                app.log_dragging_selection || app.log_selection_anchor.is_some();
                            if !app.log_paused && !selecting && !app.filtered_log_indices.is_empty()
                            {
                                app.console_scroll.scroll_to_item(
                                    app.filtered_log_indices.len().saturating_sub(1),
                                    gpui::ScrollStrategy::Bottom,
                                );
                            }
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn is_project_running(&self, project_id: &str) -> bool {
        self.active_runs
            .iter()
            .any(|r| r.project_id.as_deref() == Some(project_id) && !r.status.is_final())
    }

    pub fn active_run_for_project(&self, project_id: &str) -> Option<&RunRecord> {
        self.active_runs
            .iter()
            .find(|r| r.project_id.as_deref() == Some(project_id) && !r.status.is_final())
    }

    pub fn rebuild_project_filter(&mut self, cx: &Context<Self>) {
        let query = self
            .library_search_input
            .read(cx)
            .value()
            .trim()
            .to_ascii_lowercase();
        self.filtered_project_indices = self
            .projects
            .iter()
            .enumerate()
            .filter(|(_, p)| {
                let tab_ok = match self.library_filter {
                    LibraryFilter::All => true,
                    LibraryFilter::Trusted => p.trust_level == TrustLevel::Trusted,
                    LibraryFilter::Untrusted => p.trust_level == TrustLevel::Untrusted,
                    LibraryFilter::Running => self.is_project_running(&p.id),
                };
                if !tab_ok {
                    return false;
                }
                if query.is_empty() {
                    return true;
                }
                p.name.to_ascii_lowercase().contains(&query)
                    || p.origin_url
                        .as_deref()
                        .unwrap_or("")
                        .to_ascii_lowercase()
                        .contains(&query)
                    || p.detected_runtime_json
                        .as_deref()
                        .unwrap_or("")
                        .to_ascii_lowercase()
                        .contains(&query)
            })
            .map(|(i, _)| i)
            .collect();
    }

    pub fn rebuild_log_filter(&mut self, cx: &Context<Self>) {
        self.rebuild_log_filter_inner(cx, true);
    }

    fn rebuild_log_filter_inner(&mut self, cx: &Context<Self>, clear_selection: bool) {
        let q = self
            .log_search_input
            .read(cx)
            .value()
            .trim()
            .to_ascii_lowercase();
        self.filtered_log_indices = self
            .log_lines
            .iter()
            .enumerate()
            .filter(|(_, line)| {
                let stream_ok = match self.log_filter {
                    LogFilter::All => true,
                    LogFilter::Stdout => line.stream == LogStream::Stdout,
                    LogFilter::Stderr => line.stream == LogStream::Stderr,
                    LogFilter::App => line.stream == LogStream::App,
                };
                if !stream_ok {
                    return false;
                }
                if q.is_empty() {
                    return true;
                }
                line.text.to_ascii_lowercase().contains(&q)
            })
            .map(|(i, _)| i)
            .collect();
        if clear_selection {
            self.log_selection_anchor = None;
            self.log_selection_end = None;
            self.log_dragging_selection = false;
        }
    }

    pub fn open_project(&mut self, project_id: String, tab: ProjectTab, cx: &mut Context<Self>) {
        self.active_project_id = Some(project_id.clone());
        self.active_project_tab = tab;
        self.screen = Screen::Project;
        self.loading_workspace = true;
        self.fs_current_dir.clear();
        self.fs_selected_file = None;
        self.fs_editing = false;
        self.fs_confirm_exec_save = false;
        self.fs_show_new_entry = false;
        self.fs_undo_stack.clear();
        self.fs_redo_stack.clear();
        self.fs_read_sel_anchor = None;
        self.fs_read_sel_end = None;
        self.fs_read_dragging = false;
        self.fs_search_results.clear();
        self.config_validation = None;
        self.config_undo_stack.clear();
        self.config_redo_stack.clear();
        self.log_selection_anchor = None;
        self.log_selection_end = None;
        self.log_dragging_selection = false;
        cx.notify();

        let loc = self.locale;
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { fetch_project_workspace(&project_id, "", loc) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.loading_workspace = false;
                match res {
                    Ok(ws) => {
                        app.log_lines = ws.latest_logs.lines.clone();
                        app.log_next_seq = ws.latest_logs.next_seq;
                        app.log_guidance = ws.latest_logs.guidance.clone();
                        app.fs_entries = ws.tree.clone();
                        app.config_lines = if ws.toml_source.is_empty() {
                            vec![String::new()]
                        } else {
                            ws.toml_source.lines().map(ToString::to_string).collect()
                        };
                        app.config_selected_line = 0;
                        app.config_undo_stack.clear();
                        app.config_redo_stack.clear();
                        let first_cfg = app.config_lines.first().cloned().unwrap_or_default();
                        app.config_line_input
                            .update(cx, |i, cx| i.set_value_silent(first_cfg, cx));
                        app.workspace = Some(ws);
                        app.rebuild_log_filter(cx);
                    }
                    Err(err) => {
                        app.push_error_toast(&err, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn reload_active_workspace(&mut self, cx: &mut Context<Self>) {
        if let Some(pid) = self.active_project_id.clone() {
            let dir = self.fs_current_dir.clone();
            let loc = self.locale;
            cx.spawn(async move |this, cx| {
                let res = cx
                    .background_executor()
                    .spawn(async move { fetch_project_workspace(&pid, &dir, loc) })
                    .await;
                let _ = this.update(cx, |app, cx| {
                    if let Ok(ws) = res {
                        app.log_lines = ws.latest_logs.lines.clone();
                        app.log_next_seq = ws.latest_logs.next_seq;
                        app.log_guidance = ws.latest_logs.guidance.clone();
                        app.fs_entries = ws.tree.clone();
                        app.workspace = Some(ws);
                        app.rebuild_log_filter(cx);
                    }
                    cx.notify();
                });
            })
            .detach();
        }
    }

    pub fn trigger_project_play_stop(&mut self, project: &Project, cx: &mut Context<Self>) {
        if project.trust_level == TrustLevel::Blocked {
            self.push_toast(tr(self.locale, "err.trust_required"), ToastTone::Error, cx);
            return;
        }
        if let Some(run) = self.active_run_for_project(&project.id) {
            let run_id = run.id.clone();
            self.trigger_stop_run(run_id, cx);
            return;
        }
        if project.trust_level == TrustLevel::Untrusted || project.trust_needs_reconfirm {
            self.modal = Some(ModalKind::TrustDecision {
                project_id: project.id.clone(),
                choice: None,
            });
            cx.notify();
            return;
        }
        self.open_run_preview(project.id.clone(), "host".to_string(), cx);
    }

    pub fn trigger_stop_run(&mut self, run_id: String, cx: &mut Context<Self>) {
        let loc = self.locale;
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { stop_run(&run_id, loc) })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(()) => {
                    app.push_toast(tr(loc, "action.stop"), ToastTone::Neutral, cx);
                    app.refresh_snapshot(cx);
                    app.reload_active_workspace(cx);
                }
                Err(err) => app.push_error_toast(&err, cx),
            });
        })
        .detach();
    }

    pub fn open_import_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.import_error = None;
        self.import_in_progress = false;
        self.import_url_input.update(cx, |i, cx| i.clear(cx));
        self.import_name_input.update(cx, |i, cx| i.clear(cx));
        self.modal = Some(ModalKind::ImportRepo);
        let fh = self.import_url_input.focus_handle(cx);
        window.focus(&fh);
        cx.notify();
    }

    pub fn submit_import_repo(&mut self, cx: &mut Context<Self>) {
        if self.import_in_progress {
            return;
        }
        let raw = self.import_url_input.read(cx).value().trim().to_string();
        let preview = preview_repo_input(&raw);
        if !preview.valid {
            self.import_error = Some(preview.error_code.unwrap_or("invalid_input").to_string());
            cx.notify();
            return;
        }
        let is_local = preview.kind == Some(RepoTargetKind::LocalPath);
        let custom_name = self.import_name_input.read(cx).value().trim().to_string();
        let name_opt = (!custom_name.is_empty()).then_some(custom_name);
        let loc = self.locale;
        self.import_in_progress = true;
        self.import_error = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { import_project(&raw, is_local, name_opt.as_deref(), loc) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.import_in_progress = false;
                match res {
                    Ok(new_project_id) => {
                        app.modal = Some(ModalKind::TrustDecision {
                            project_id: new_project_id,
                            choice: None,
                        });
                        app.refresh_snapshot(cx);
                    }
                    Err(err) => {
                        app.import_error =
                            Some(format!("{} ({})", err.summary, err.technical_detail));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn confirm_trust_decision(&mut self, cx: &mut Context<Self>) {
        let Some(ModalKind::TrustDecision {
            project_id,
            choice: Some(choice),
        }) = self.modal.clone()
        else {
            return;
        };
        let loc = self.locale;
        match choice {
            TrustDialogChoice::ReadOnly => {
                self.modal = None;
                self.open_project(project_id, ProjectTab::Files, cx);
            }
            TrustDialogChoice::Sandbox => {
                self.open_run_preview(project_id, "sandbox".to_string(), cx);
            }
            TrustDialogChoice::Host => {
                self.modal = None;
                cx.spawn(async move |this, cx| {
                    let res = cx
                        .background_executor()
                        .spawn(async move {
                            change_trust_via_ui(
                                &project_id,
                                TrustLevel::Trusted,
                                "UI trust confirmation",
                                loc,
                            )
                            .map(|_| project_id)
                        })
                        .await;
                    let _ = this.update(cx, |app, cx| match res {
                        Ok(pid) => {
                            app.refresh_snapshot(cx);
                            app.reload_active_workspace(cx);
                            app.open_run_preview(pid, "host".to_string(), cx);
                        }
                        Err(err) => app.push_error_toast(&err, cx),
                    });
                })
                .detach();
            }
            TrustDialogChoice::Block | TrustDialogChoice::Untrust => {
                let target = if choice == TrustDialogChoice::Block {
                    TrustLevel::Blocked
                } else {
                    TrustLevel::Untrusted
                };
                self.modal = None;
                cx.spawn(async move |this, cx| {
                    let res = cx
                        .background_executor()
                        .spawn(async move {
                            change_trust_via_ui(&project_id, target, "UI trust change", loc)
                        })
                        .await;
                    let _ = this.update(cx, |app, cx| match res {
                        Ok(_) => {
                            app.refresh_snapshot(cx);
                            app.reload_active_workspace(cx);
                            app.push_toast(tr(loc, "action.confirm"), ToastTone::Warning, cx);
                        }
                        Err(err) => app.push_error_toast(&err, cx),
                    });
                })
                .detach();
            }
        }
    }

    pub fn open_run_preview(&mut self, project_id: String, mode: String, cx: &mut Context<Self>) {
        let loc = self.locale;
        self.modal = Some(ModalKind::RunPreview {
            project_id: project_id.clone(),
            mode: mode.clone(),
            loading: true,
            preview: None,
            error: None,
            show_all_findings: false,
        });
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { request_run_preview(&project_id, &mode, loc) })
                .await;
            let _ = this.update(cx, |app, cx| {
                if let Some(ModalKind::RunPreview {
                    loading,
                    preview,
                    error,
                    ..
                }) = &mut app.modal
                {
                    *loading = false;
                    match res {
                        Ok(pv) => *preview = Some(pv),
                        Err(err) => *error = Some(err),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn confirm_start_run(&mut self, cx: &mut Context<Self>) {
        let Some(ModalKind::RunPreview {
            project_id,
            mode,
            preview: Some(pv),
            ..
        }) = self.modal.clone()
        else {
            return;
        };
        let token = pv.preview_token;
        let loc = self.locale;
        self.modal = None;
        self.open_project(project_id.clone(), ProjectTab::Terminal, cx);
        self.push_toast(tr(loc, "action.play"), ToastTone::Neutral, cx);

        cx.spawn(async move |this, cx| {
            let pid_clone = project_id.clone();
            let res = cx
                .background_executor()
                .spawn(async move { start_run_with_preview(&pid_clone, &mode, &token, loc) })
                .await;
            let _ = this.update(cx, |app, cx| {
                match res {
                    Ok(started) => {
                        let tone = if started.status == RunStatus::Failed {
                            ToastTone::Error
                        } else {
                            ToastTone::Trusted
                        };
                        app.push_toast(
                            format!(
                                "run {} -> {} (exit {:?})",
                                started.run_id,
                                started.status.as_str(),
                                started.exit_code
                            ),
                            tone,
                            cx,
                        );
                    }
                    Err(err) => app.push_error_toast(&err, cx),
                }
                app.refresh_snapshot(cx);
                app.reload_active_workspace(cx);
            });
        })
        .detach();
    }

    pub fn navigate_fs_dir(&mut self, rel_dir: String, cx: &mut Context<Self>) {
        let Some(pid) = self.active_project_id.clone() else {
            return;
        };
        self.fs_current_dir = rel_dir.clone();
        let loc = self.locale;
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { list_fs_tree(&pid, &rel_dir, loc) })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(entries) => {
                    app.fs_entries = entries;
                    cx.notify();
                }
                Err(err) => app.push_error_toast(&err, cx),
            });
        })
        .detach();
    }

    pub fn open_fs_file(&mut self, rel_path: String, cx: &mut Context<Self>) {
        let Some(pid) = self.active_project_id.clone() else {
            return;
        };
        let loc = self.locale;
        self.fs_editing = false;
        self.fs_confirm_exec_save = false;
        self.fs_undo_stack.clear();
        self.fs_redo_stack.clear();
        self.fs_read_sel_anchor = None;
        self.fs_read_sel_end = None;
        self.fs_read_dragging = false;
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { read_fs_file(&pid, &rel_path, loc) })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(file) => {
                    let lines: Vec<String> = file
                        .content
                        .as_deref()
                        .unwrap_or("")
                        .lines()
                        .map(ToString::to_string)
                        .collect();
                    app.fs_editor_lines = if lines.is_empty() {
                        vec![String::new()]
                    } else {
                        lines
                    };
                    app.fs_editor_selected_line = 0;
                    app.fs_undo_stack.clear();
                    app.fs_redo_stack.clear();
                    let first = app.fs_editor_lines[0].clone();
                    app.fs_line_input
                        .update(cx, |i, cx| i.set_value_silent(first, cx));
                    app.fs_selected_file = Some(file);
                    cx.notify();
                }
                Err(err) => app.push_error_toast(&err, cx),
            });
        })
        .detach();
    }

    pub fn select_fs_editor_line(&mut self, ix: usize, cx: &mut Context<Self>) {
        if ix < self.fs_editor_lines.len() {
            self.fs_editor_selected_line = ix;
            let val = self.fs_editor_lines[ix].clone();
            self.fs_line_input
                .update(cx, |i, cx| i.set_value_silent(val, cx));
            cx.notify();
        }
    }

    pub fn select_fs_editor_line_focus(
        &mut self,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.fs_editing && self.fs_editor_selected_line == ix {
            let fh = self.fs_line_input.focus_handle(cx);
            window.focus(&fh);
            return;
        }
        self.select_fs_editor_line(ix, cx);
        if self.fs_editing {
            let fh = self.fs_line_input.focus_handle(cx);
            window.focus(&fh);
        }
    }

    pub fn enter_fs_edit_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.fs_editing = true;
        self.fs_confirm_exec_save = false;
        self.fs_read_sel_anchor = None;
        self.fs_read_sel_end = None;
        self.fs_read_dragging = false;
        let idx = self
            .fs_editor_selected_line
            .min(self.fs_editor_lines.len().saturating_sub(1));
        self.select_fs_editor_line_focus(idx, window, cx);
    }

    pub fn push_fs_undo_snapshot(&mut self, cx: &Context<Self>) {
        let cursor = self.fs_line_input.read(cx).cursor_byte_offset();
        self.push_fs_undo_snapshot_at(cursor);
    }

    fn push_fs_undo_snapshot_at(&mut self, cursor: usize) {
        let snap = EditorDocSnapshot {
            lines: self.fs_editor_lines.clone(),
            selected_line: self.fs_editor_selected_line,
            cursor,
        };
        if self.fs_undo_stack.len() >= MAX_DOC_UNDO {
            self.fs_undo_stack.remove(0);
        }
        self.fs_undo_stack.push(snap);
        self.fs_redo_stack.clear();
    }

    pub fn undo_fs_editor(&mut self, cx: &mut Context<Self>) {
        let Some(prev) = self.fs_undo_stack.pop() else {
            return;
        };
        let cur = EditorDocSnapshot {
            lines: self.fs_editor_lines.clone(),
            selected_line: self.fs_editor_selected_line,
            cursor: self.fs_line_input.read(cx).cursor_byte_offset(),
        };
        self.fs_redo_stack.push(cur);
        self.fs_editor_lines = if prev.lines.is_empty() {
            vec![String::new()]
        } else {
            prev.lines
        };
        let idx = prev
            .selected_line
            .min(self.fs_editor_lines.len().saturating_sub(1));
        self.fs_editor_selected_line = idx;
        let line_val = self.fs_editor_lines[idx].clone();
        self.fs_line_input.update(cx, |i, cx| {
            i.set_value_with_cursor_silent(line_val, prev.cursor, cx)
        });
        cx.notify();
    }

    pub fn redo_fs_editor(&mut self, cx: &mut Context<Self>) {
        let Some(next) = self.fs_redo_stack.pop() else {
            return;
        };
        let cur = EditorDocSnapshot {
            lines: self.fs_editor_lines.clone(),
            selected_line: self.fs_editor_selected_line,
            cursor: self.fs_line_input.read(cx).cursor_byte_offset(),
        };
        self.fs_undo_stack.push(cur);
        self.fs_editor_lines = if next.lines.is_empty() {
            vec![String::new()]
        } else {
            next.lines
        };
        let idx = next
            .selected_line
            .min(self.fs_editor_lines.len().saturating_sub(1));
        self.fs_editor_selected_line = idx;
        let line_val = self.fs_editor_lines[idx].clone();
        self.fs_line_input.update(cx, |i, cx| {
            i.set_value_with_cursor_silent(line_val, next.cursor, cx)
        });
        cx.notify();
    }

    pub fn paste_multiline_into_fs(&mut self, raw: &str, cx: &mut Context<Self>) {
        let idx = self.fs_editor_selected_line;
        if idx >= self.fs_editor_lines.len() {
            return;
        }
        self.push_fs_undo_snapshot(cx);
        let sel = self.fs_line_input.read(cx).selected_range();
        let (new_idx, new_cursor) = apply_multiline_paste(&mut self.fs_editor_lines, idx, sel, raw);
        self.fs_editor_selected_line = new_idx;
        let line_val = self.fs_editor_lines[new_idx].clone();
        self.fs_line_input.update(cx, |i, cx| {
            i.set_value_with_cursor_silent(line_val, new_cursor, cx)
        });
        cx.notify();
    }

    pub fn push_config_undo_snapshot(&mut self, cx: &Context<Self>) {
        let cursor = self.config_line_input.read(cx).cursor_byte_offset();
        self.push_config_undo_snapshot_at(cursor);
    }

    fn push_config_undo_snapshot_at(&mut self, cursor: usize) {
        let snap = EditorDocSnapshot {
            lines: self.config_lines.clone(),
            selected_line: self.config_selected_line,
            cursor,
        };
        if self.config_undo_stack.len() >= MAX_DOC_UNDO {
            self.config_undo_stack.remove(0);
        }
        self.config_undo_stack.push(snap);
        self.config_redo_stack.clear();
    }

    pub fn undo_config_editor(&mut self, cx: &mut Context<Self>) {
        let Some(prev) = self.config_undo_stack.pop() else {
            return;
        };
        let cur = EditorDocSnapshot {
            lines: self.config_lines.clone(),
            selected_line: self.config_selected_line,
            cursor: self.config_line_input.read(cx).cursor_byte_offset(),
        };
        self.config_redo_stack.push(cur);
        self.config_lines = if prev.lines.is_empty() {
            vec![String::new()]
        } else {
            prev.lines
        };
        let idx = prev
            .selected_line
            .min(self.config_lines.len().saturating_sub(1));
        self.config_selected_line = idx;
        let line_val = self.config_lines[idx].clone();
        self.config_line_input.update(cx, |i, cx| {
            i.set_value_with_cursor_silent(line_val, prev.cursor, cx)
        });
        cx.notify();
    }

    pub fn redo_config_editor(&mut self, cx: &mut Context<Self>) {
        let Some(next) = self.config_redo_stack.pop() else {
            return;
        };
        let cur = EditorDocSnapshot {
            lines: self.config_lines.clone(),
            selected_line: self.config_selected_line,
            cursor: self.config_line_input.read(cx).cursor_byte_offset(),
        };
        self.config_undo_stack.push(cur);
        self.config_lines = if next.lines.is_empty() {
            vec![String::new()]
        } else {
            next.lines
        };
        let idx = next
            .selected_line
            .min(self.config_lines.len().saturating_sub(1));
        self.config_selected_line = idx;
        let line_val = self.config_lines[idx].clone();
        self.config_line_input.update(cx, |i, cx| {
            i.set_value_with_cursor_silent(line_val, next.cursor, cx)
        });
        cx.notify();
    }

    pub fn paste_multiline_into_config(&mut self, raw: &str, cx: &mut Context<Self>) {
        let idx = self.config_selected_line;
        if idx >= self.config_lines.len() {
            return;
        }
        self.push_config_undo_snapshot(cx);
        let sel = self.config_line_input.read(cx).selected_range();
        let (new_idx, new_cursor) = apply_multiline_paste(&mut self.config_lines, idx, sel, raw);
        self.config_selected_line = new_idx;
        let line_val = self.config_lines[new_idx].clone();
        self.config_line_input.update(cx, |i, cx| {
            i.set_value_with_cursor_silent(line_val, new_cursor, cx)
        });
        cx.notify();
    }

    pub fn fs_read_selection_range(&self) -> Option<(usize, usize)> {
        let (Some(a), Some(b)) = (self.fs_read_sel_anchor, self.fs_read_sel_end) else {
            return None;
        };
        if self.fs_editor_lines.is_empty() {
            return None;
        }
        let max_ix = self.fs_editor_lines.len() - 1;
        Some((a.min(b).min(max_ix), a.max(b).min(max_ix)))
    }

    pub fn copy_fs_read_selection(&mut self, cx: &mut Context<Self>) {
        let text = if let Some((start, end)) = self.fs_read_selection_range() {
            self.fs_editor_lines[start..=end].join("\n")
        } else {
            self.fs_editor_lines.join("\n")
        };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.push_toast(
            tr(self.locale, "files.copied_lines"),
            ToastTone::Neutral,
            cx,
        );
    }

    pub fn format_active_file(&mut self, cx: &mut Context<Self>) {
        self.push_fs_undo_snapshot(cx);
        let lang = self
            .fs_selected_file
            .as_ref()
            .map(|f| detect_language(&f.path))
            .unwrap_or(crate::syntax::SyntaxLang::Plain);
        let formatted = try_format_lines(lang, &self.fs_editor_lines);
        self.fs_editor_lines = if formatted.is_empty() {
            vec![String::new()]
        } else {
            formatted
        };
        let idx = self
            .fs_editor_selected_line
            .min(self.fs_editor_lines.len().saturating_sub(1));
        self.select_fs_editor_line(idx, cx);
        self.push_toast(tr(self.locale, "files.formatted"), ToastTone::Neutral, cx);
    }

    pub fn select_config_line(&mut self, ix: usize, cx: &mut Context<Self>) {
        if ix < self.config_lines.len() {
            self.config_selected_line = ix;
            let val = self.config_lines[ix].clone();
            self.config_line_input
                .update(cx, |i, cx| i.set_value_silent(val, cx));
            cx.notify();
        }
    }

    pub fn select_config_line_focus(
        &mut self,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.config_selected_line == ix {
            let fh = self.config_line_input.focus_handle(cx);
            window.focus(&fh);
            return;
        }
        self.select_config_line(ix, cx);
        let fh = self.config_line_input.focus_handle(cx);
        window.focus(&fh);
    }

    pub fn save_active_file(&mut self, cx: &mut Context<Self>) {
        let (Some(pid), Some(file)) = (
            self.active_project_id.clone(),
            self.fs_selected_file.clone(),
        ) else {
            return;
        };
        let affects_exec = self
            .fs_entries
            .iter()
            .find(|e| e.path == file.path)
            .is_some_and(|e| e.affects_execution);
        if affects_exec && !self.fs_confirm_exec_save {
            self.fs_confirm_exec_save = true;
            cx.notify();
            return;
        }
        let content = self.fs_editor_lines.join("\n") + "\n";
        let base_sha = file.sha256.clone();
        let path = file.path.clone();
        let loc = self.locale;
        cx.spawn(async move |this, cx| {
            let p_clone = path.clone();
            let res = cx
                .background_executor()
                .spawn(async move { write_fs_file(&pid, &p_clone, &content, Some(&base_sha), loc) })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(_) => {
                    app.fs_editing = false;
                    app.fs_confirm_exec_save = false;
                    app.push_toast(
                        format!("{}: {}", path, tr(loc, "action.save")),
                        ToastTone::Trusted,
                        cx,
                    );
                    app.open_fs_file(path, cx);
                    app.reload_active_workspace(cx);
                }
                Err(err) => app.push_error_toast(&err, cx),
            });
        })
        .detach();
    }

    pub fn create_new_fs_entry(&mut self, kind: &'static str, cx: &mut Context<Self>) {
        let Some(pid) = self.active_project_id.clone() else {
            return;
        };
        let raw = self
            .fs_new_entry_input
            .read(cx)
            .value()
            .trim()
            .trim_end_matches('/')
            .to_string();
        if raw.is_empty() {
            return;
        }
        let target = if self.fs_current_dir.is_empty() {
            raw
        } else {
            format!("{}/{raw}", self.fs_current_dir)
        };
        let created_path = target.clone();
        let loc = self.locale;
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { create_fs_entry(&pid, &target, kind, loc) })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(()) => {
                    app.fs_new_entry_input.update(cx, |i, cx| i.clear(cx));
                    app.fs_show_new_entry = false;
                    let cur = app.fs_current_dir.clone();
                    app.navigate_fs_dir(cur, cx);
                    if kind == "file" {
                        app.open_fs_file(created_path, cx);
                    }
                    app.push_toast(tr(loc, "action.create"), ToastTone::Trusted, cx);
                }
                Err(err) => app.push_error_toast(&err, cx),
            });
        })
        .detach();
    }

    pub fn trigger_fs_search(&mut self, cx: &mut Context<Self>) {
        let Some(pid) = self.active_project_id.clone() else {
            return;
        };
        let query = self.fs_search_input.read(cx).value().trim().to_string();
        if query.is_empty() {
            self.fs_search_results.clear();
            cx.notify();
            return;
        }
        let loc = self.locale;
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { search_fs(&pid, &query, loc) })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(matches) => {
                    app.fs_search_results = matches;
                    cx.notify();
                }
                Err(err) => app.push_error_toast(&err, cx),
            });
        })
        .detach();
    }

    pub fn trigger_git_commit(&mut self, cx: &mut Context<Self>) {
        let Some(pid) = self.active_project_id.clone() else {
            return;
        };
        let msg = self.git_commit_input.read(cx).value().trim().to_string();
        if msg.is_empty() {
            return;
        }
        let loc = self.locale;
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { git_commit(&pid, &msg, loc) })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(hash) => {
                    app.git_commit_input.update(cx, |i, cx| i.clear(cx));
                    app.push_toast(format!("commit {hash}"), ToastTone::Trusted, cx);
                    app.reload_active_workspace(cx);
                }
                Err(err) => app.push_error_toast(&err, cx),
            });
        })
        .detach();
    }

    pub fn trigger_git_pull(&mut self, cx: &mut Context<Self>) {
        let Some(pid) = self.active_project_id.clone() else {
            return;
        };
        let loc = self.locale;
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { git_pull(&pid, loc) })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok((hash, reconfirm)) => {
                    let msg = if reconfirm {
                        format!("pull {hash}: {}", tr(loc, "trust.needs_reconfirm"))
                    } else {
                        format!("pull {hash}")
                    };
                    app.push_toast(
                        msg,
                        if reconfirm {
                            ToastTone::Warning
                        } else {
                            ToastTone::Trusted
                        },
                        cx,
                    );
                    app.refresh_snapshot(cx);
                    app.reload_active_workspace(cx);
                }
                Err(err) => app.push_error_toast(&err, cx),
            });
        })
        .detach();
    }

    pub fn trigger_open_external_editor(&mut self, cx: &mut Context<Self>) {
        let Some(pid) = self.active_project_id.clone() else {
            return;
        };
        let path = self
            .fs_selected_file
            .as_ref()
            .map(|f| f.path.clone())
            .unwrap_or_else(|| ".".to_string());
        let loc = self.locale;
        let editor = (!self.external_editor.trim().is_empty())
            .then(|| self.external_editor.trim().to_string());
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { open_in_external_editor(&pid, &path, editor.as_deref(), loc) })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(opened) => {
                    let short = opened.rsplit(['/', '\\']).next().unwrap_or(&opened);
                    app.push_toast(
                        format!("{}: {short}", tr(loc, "project.open_editor")),
                        ToastTone::Trusted,
                        cx,
                    );
                }
                Err(err) => app.push_error_toast(&err, cx),
            });
        })
        .detach();
    }

    pub fn trigger_validate_toml(&mut self, cx: &mut Context<Self>) {
        let text = self.config_lines.join("\n");
        let loc = self.locale;
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { validate_toml(&text, loc) })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(report) => {
                    app.config_validation = Some(report);
                    cx.notify();
                }
                Err(err) => app.push_error_toast(&err, cx),
            });
        })
        .detach();
    }

    pub fn trigger_save_toml(&mut self, cx: &mut Context<Self>) {
        let Some(pid) = self.active_project_id.clone() else {
            return;
        };
        let text = self.config_lines.join("\n") + "\n";
        let base_sha = self.workspace.as_ref().and_then(|w| w.toml_sha.clone());
        let loc = self.locale;
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    let validation = validate_toml(&text, loc)?;
                    if !validation.valid {
                        return Ok::<_, IpcCallError>((validation, None));
                    }
                    let sha =
                        write_fs_file(&pid, ".craterun.toml", &text, base_sha.as_deref(), loc)?;
                    Ok((validation, Some(sha)))
                })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok((val, Some(_))) => {
                    app.config_validation = Some(val);
                    app.push_toast(tr(loc, "config.save_btn"), ToastTone::Trusted, cx);
                    app.reload_active_workspace(cx);
                }
                Ok((val, None)) => {
                    app.config_validation = Some(val);
                    cx.notify();
                }
                Err(err) => app.push_error_toast(&err, cx),
            });
        })
        .detach();
    }

    pub fn trigger_save_secret(&mut self, cx: &mut Context<Self>) {
        let Some(pid) = self.active_project_id.clone() else {
            return;
        };
        let name = self.secret_name_input.read(cx).value().trim().to_string();
        let value = self.secret_value_input.read(cx).value().to_string();
        if name.is_empty() || value.is_empty() {
            return;
        }
        // Immediately clear secret value from UI input buffer (FR-10).
        self.secret_value_input.update(cx, |i, cx| i.clear(cx));
        let loc = self.locale;
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { set_secret(&pid, &name, &value, loc) })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(()) => {
                    app.secret_name_input.update(cx, |i, cx| i.clear(cx));
                    app.push_toast(tr(loc, "secrets.saved"), ToastTone::Trusted, cx);
                    app.reload_active_workspace(cx);
                }
                Err(err) => app.push_error_toast(&err, cx),
            });
        })
        .detach();
    }

    pub fn log_selection_range(&self) -> Option<(usize, usize)> {
        let (Some(a), Some(b)) = (self.log_selection_anchor, self.log_selection_end) else {
            return None;
        };
        if self.filtered_log_indices.is_empty() {
            return None;
        }
        let max_ix = self.filtered_log_indices.len() - 1;
        Some((a.min(b).min(max_ix), a.max(b).min(max_ix)))
    }

    pub fn clear_log_selection(&mut self, cx: &mut Context<Self>) {
        self.log_selection_anchor = None;
        self.log_selection_end = None;
        self.log_dragging_selection = false;
        cx.notify();
    }

    pub fn copy_single_log_line(&mut self, filtered_ix: usize, cx: &mut Context<Self>) {
        if let Some(&orig_ix) = self.filtered_log_indices.get(filtered_ix)
            && let Some(l) = self.log_lines.get(orig_ix)
        {
            cx.write_to_clipboard(ClipboardItem::new_string(l.text.clone()));
            self.push_toast(
                tr(self.locale, "console.copied_lines"),
                ToastTone::Neutral,
                cx,
            );
        }
    }

    pub fn copy_text_with_toast(
        &mut self,
        text: String,
        toast_key: &'static str,
        cx: &mut Context<Self>,
    ) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.push_toast(tr(self.locale, toast_key), ToastTone::Neutral, cx);
    }

    pub fn copy_filtered_logs(&mut self, cx: &mut Context<Self>) {
        let indices: &[usize] = if let Some((start, end)) = self.log_selection_range() {
            &self.filtered_log_indices[start..=end]
        } else {
            &self.filtered_log_indices
        };
        let mut lines = Vec::with_capacity(indices.len());
        for &ix in indices {
            if let Some(l) = self.log_lines.get(ix) {
                if self.log_show_timestamps {
                    lines.push(format!("[{}] {}", l.ts, l.text));
                } else {
                    lines.push(l.text.clone());
                }
            }
        }
        cx.write_to_clipboard(ClipboardItem::new_string(lines.join("\n")));
        self.log_copy_warning = true;
        self.push_toast(
            tr(self.locale, "console.sensitive_warning"),
            ToastTone::Warning,
            cx,
        );
    }

    pub fn reload_snippets(&mut self, cx: &mut Context<Self>) {
        let q = self
            .snippet_search_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        let loc = self.locale;
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { list_snippets(Some(&q), loc) })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(list) => {
                    let first_id = list.first().map(|s| s.id.clone());
                    app.snippets = list;
                    if app.selected_snippet.is_none() {
                        if let Some(id) = first_id {
                            app.load_snippet_detail(id, cx);
                        }
                    }
                    cx.notify();
                }
                Err(err) => app.push_error_toast(&err, cx),
            });
        })
        .detach();
    }

    pub fn load_snippet_detail(&mut self, id: String, cx: &mut Context<Self>) {
        let loc = self.locale;
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { get_snippet_detail(&id, loc) })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(detail) => {
                    app.selected_snippet = Some(detail);
                    cx.notify();
                }
                Err(err) => app.push_error_toast(&err, cx),
            });
        })
        .detach();
    }

    pub fn submit_create_snippet(&mut self, cx: &mut Context<Self>) {
        let name = self.snippet_name_input.read(cx).value().trim().to_string();
        let lang = self.snippet_lang_input.read(cx).value().trim().to_string();
        let desc = self.snippet_desc_input.read(cx).value().trim().to_string();
        let body = self.snippet_body_input.read(cx).value().to_string();
        if name.is_empty() || lang.is_empty() || body.is_empty() {
            return;
        }
        let loc = self.locale;
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { create_snippet(&name, &lang, &desc, &body, loc) })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(id) => {
                    app.snippet_creating = false;
                    app.snippet_name_input.update(cx, |i, cx| i.clear(cx));
                    app.snippet_lang_input.update(cx, |i, cx| i.clear(cx));
                    app.snippet_desc_input.update(cx, |i, cx| i.clear(cx));
                    app.snippet_body_input.update(cx, |i, cx| i.clear(cx));
                    app.push_toast(tr(loc, "snippets.created"), ToastTone::Warning, cx);
                    app.reload_snippets(cx);
                    app.load_snippet_detail(id, cx);
                }
                Err(err) => app.push_error_toast(&err, cx),
            });
        })
        .detach();
    }

    pub fn trigger_run_doctor(&mut self, cx: &mut Context<Self>) {
        self.trigger_run_doctor_with_feedback(false, cx);
    }

    pub fn trigger_run_doctor_with_feedback(&mut self, notify_user: bool, cx: &mut Context<Self>) {
        self.loading_doctor = true;
        let loc = self.locale;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { run_doctor_checks(loc) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.loading_doctor = false;
                match res {
                    Ok(checks) => {
                        let ok_cnt = checks.iter().filter(|c| c.status == "ok").count();
                        let warn_cnt = checks.iter().filter(|c| c.status == "warning").count();
                        let err_cnt = checks.iter().filter(|c| c.status == "error").count();
                        let ts = now_utc();
                        let short_time = ts
                            .split_once('T')
                            .map(|(_, t)| t.trim_end_matches('Z').chars().take(8).collect())
                            .unwrap_or(ts);
                        app.doctor_last_run = Some(short_time);
                        app.doctor_checks = checks;
                        if notify_user {
                            let tone = if err_cnt > 0 {
                                ToastTone::Error
                            } else if warn_cnt > 0 {
                                ToastTone::Warning
                            } else {
                                ToastTone::Trusted
                            };
                            let msg = match loc {
                                Locale::Id => format!(
                                    "{}: {ok_cnt} ok, {warn_cnt} peringatan, {err_cnt} galat",
                                    tr(loc, "settings.doctor.done")
                                ),
                                Locale::En => format!(
                                    "{}: {ok_cnt} ok, {warn_cnt} warning, {err_cnt} error",
                                    tr(loc, "settings.doctor.done")
                                ),
                            };
                            app.push_toast(msg, tone, cx);
                        }
                    }
                    Err(err) => app.push_error_toast(&err, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn trigger_save_ai_config(&mut self, clear_key: bool, cx: &mut Context<Self>) {
        let protocol = self.ai_protocol.clone();
        let base_url = self.ai_endpoint_input.read(cx).value().trim().to_string();
        let model = self.ai_model_input.read(cx).value().trim().to_string();
        let raw_key = self.ai_api_key_input.read(cx).value().trim().to_string();
        let api_key = if clear_key || raw_key.is_empty() {
            None
        } else {
            Some(raw_key)
        };
        self.ai_api_key_input.update(cx, |i, cx| i.clear(cx));
        let loc = self.locale;
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    save_ai_config(
                        &protocol,
                        &base_url,
                        &model,
                        api_key.as_deref(),
                        clear_key,
                        loc,
                    )
                })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(saved) => {
                    app.ai_has_api_key = saved.has_api_key;
                    app.ai_url_warning = saved.warning;
                    let key = if clear_key {
                        "settings.ai.key_cleared"
                    } else {
                        "settings.ai.saved"
                    };
                    app.push_toast(tr(loc, key), ToastTone::Trusted, cx);
                    cx.notify();
                }
                Err(err) => app.push_error_toast(&err, cx),
            });
        })
        .detach();
    }

    pub fn copy_redacted_doctor(&mut self, cx: &mut Context<Self>) {
        let report = format_redacted_doctor_report(&self.doctor_checks);
        cx.write_to_clipboard(ClipboardItem::new_string(report));
        self.push_toast(
            tr(self.locale, "settings.doctor.copied"),
            ToastTone::Neutral,
            cx,
        );
    }

    pub fn trigger_update_check(&mut self, cx: &mut Context<Self>) {
        let loc = self.locale;
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { check_updates(loc) })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(info) => {
                    app.update_result = Some(info);
                    cx.notify();
                }
                Err(err) => app.push_error_toast(&err, cx),
            });
        })
        .detach();
    }

    pub fn execute_confirmed_action(&mut self, cx: &mut Context<Self>) {
        let Some(ModalKind::Confirm(action)) = self.modal.take() else {
            return;
        };
        let loc = self.locale;
        match action {
            ConfirmAction::RemoveProject { project_id, .. } => {
                cx.spawn(async move |this, cx| {
                    let res = cx
                        .background_executor()
                        .spawn(async move { remove_project(&project_id, loc) })
                        .await;
                    let _ = this.update(cx, |app, cx| match res {
                        Ok(()) => {
                            app.active_project_id = None;
                            app.workspace = None;
                            app.screen = Screen::Library;
                            app.push_toast(tr(loc, "action.delete"), ToastTone::Neutral, cx);
                            app.refresh_snapshot(cx);
                        }
                        Err(err) => app.push_error_toast(&err, cx),
                    });
                })
                .detach();
            }
            ConfirmAction::DeleteFile { project_id, path } => {
                cx.spawn(async move |this, cx| {
                    let res = cx
                        .background_executor()
                        .spawn(async move { delete_fs_entry(&project_id, &path, loc) })
                        .await;
                    let _ = this.update(cx, |app, cx| match res {
                        Ok(()) => {
                            app.fs_selected_file = None;
                            app.fs_editing = false;
                            let cur = app.fs_current_dir.clone();
                            app.navigate_fs_dir(cur, cx);
                            app.push_toast(tr(loc, "action.delete"), ToastTone::Neutral, cx);
                        }
                        Err(err) => app.push_error_toast(&err, cx),
                    });
                })
                .detach();
            }
            ConfirmAction::ShutdownDaemon => {
                cx.spawn(async move |this, cx| {
                    let res = cx
                        .background_executor()
                        .spawn(async move { shutdown_daemon(loc) })
                        .await;
                    let _ = this.update(cx, |app, cx| match res {
                        Ok(()) => {
                            app.push_toast(tr(loc, "daemon.disconnected"), ToastTone::Warning, cx);
                            app.refresh_snapshot(cx);
                        }
                        Err(err) => app.push_error_toast(&err, cx),
                    });
                })
                .detach();
            }
        }
    }

    pub fn palette_items(&self, cx: &Context<Self>) -> Vec<(String, String, String)> {
        let loc = self.locale;
        let mut all = vec![
            (
                "import".to_string(),
                tr(loc, "library.import_btn").to_string(),
                tr(loc, "nav.projects").to_string(),
            ),
            (
                "theme".to_string(),
                if self.theme == ThemeMode::Dark {
                    tr(loc, "settings.theme.light").to_string()
                } else {
                    tr(loc, "settings.theme.dark").to_string()
                },
                tr(loc, "settings.theme").to_string(),
            ),
            (
                "lang".to_string(),
                if loc == Locale::Id {
                    "Switch language to English".to_string()
                } else {
                    "Ganti bahasa ke Indonesia".to_string()
                },
                tr(loc, "settings.lang").to_string(),
            ),
            (
                "doctor".to_string(),
                tr(loc, "settings.doctor.run_btn").to_string(),
                tr(loc, "settings.doctor.title").to_string(),
            ),
            (
                "onboarding".to_string(),
                tr(loc, "nav.onboarding").to_string(),
                tr(loc, "nav.group.ref").to_string(),
            ),
            (
                "snippets".to_string(),
                tr(loc, "nav.snippets").to_string(),
                tr(loc, "nav.group.main").to_string(),
            ),
        ];
        for p in &self.projects {
            let trust_key = match p.trust_level {
                TrustLevel::Trusted => "trust.trusted",
                TrustLevel::Untrusted => "trust.untrusted",
                TrustLevel::Blocked => "trust.blocked",
            };
            all.push((
                format!("proj:{}", p.id),
                format!("{}: {}", tr(loc, "action.open"), p.name),
                tr(loc, trust_key).to_string(),
            ));
        }
        let q = self
            .palette_input
            .read(cx)
            .value()
            .trim()
            .to_ascii_lowercase();
        if q.is_empty() {
            // Cap unfiltered command palette list to 7 items (UX-05 / UX-06).
            all.truncate(7);
            all
        } else {
            all.into_iter()
                .filter(|(_, label, hint)| {
                    label.to_ascii_lowercase().contains(&q)
                        || hint.to_ascii_lowercase().contains(&q)
                })
                .take(12)
                .collect()
        }
    }

    pub fn run_palette_action(
        &mut self,
        action_id: &str,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.modal = None;
        match action_id {
            "import" => {
                if let Some(w) = window {
                    self.open_import_dialog(w, cx);
                } else {
                    self.modal = Some(ModalKind::ImportRepo);
                }
            }
            "theme" => {
                let next = match self.theme {
                    ThemeMode::Dark => ThemeMode::Light,
                    ThemeMode::Light => ThemeMode::Dark,
                };
                self.set_theme(next, cx);
            }
            "lang" => {
                let next = match self.locale {
                    Locale::Id => Locale::En,
                    Locale::En => Locale::Id,
                };
                self.set_locale(next, cx);
            }
            "doctor" => {
                self.screen = Screen::Settings;
                self.trigger_run_doctor_with_feedback(true, cx);
            }
            "onboarding" => {
                self.modal = Some(ModalKind::Onboarding { step: 1 });
            }
            "snippets" => {
                self.screen = Screen::Snippets;
                self.reload_snippets(cx);
            }
            other if other.starts_with("proj:") => {
                let pid = other.trim_start_matches("proj:").to_string();
                self.open_project(pid, ProjectTab::Terminal, cx);
            }
            _ => {}
        }
        cx.notify();
    }

    fn execute_selected_palette_action(&mut self, cx: &mut Context<Self>) {
        let idx = match self.modal {
            Some(ModalKind::CommandPalette { selected_index }) => selected_index,
            _ => return,
        };
        let items = self.palette_items(cx);
        if let Some((id, _, _)) = items.get(idx) {
            let id_owned = id.clone();
            self.run_palette_action(&id_owned, None, cx);
        }
    }

    // Global keyboard action handlers
    pub fn on_open_palette(
        &mut self,
        _: &OpenPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(self.modal, Some(ModalKind::CommandPalette { .. })) {
            self.modal = None;
            window.focus(&self.focus_handle);
        } else {
            self.palette_input.update(cx, |i, cx| i.clear(cx));
            self.modal = Some(ModalKind::CommandPalette { selected_index: 0 });
            let fh = self.palette_input.focus_handle(cx);
            window.focus(&fh);
        }
        cx.notify();
    }

    pub fn on_open_shortcuts(&mut self, _: &OpenShortcuts, _: &mut Window, cx: &mut Context<Self>) {
        self.modal = if matches!(self.modal, Some(ModalKind::Shortcuts)) {
            None
        } else {
            Some(ModalKind::Shortcuts)
        };
        cx.notify();
    }

    pub fn on_trigger_preview_run(
        &mut self,
        _: &TriggerPreviewRun,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.screen == Screen::Project {
            if let Some(ws) = self.workspace.clone() {
                if ws.project.trust_level != TrustLevel::Blocked {
                    let mode = if ws.project.trust_level == TrustLevel::Trusted {
                        "host"
                    } else {
                        "sandbox"
                    };
                    self.open_run_preview(ws.project.id, mode.to_string(), cx);
                }
            }
        }
    }

    pub fn on_close_modal(&mut self, _: &CloseModal, window: &mut Window, cx: &mut Context<Self>) {
        if self.modal.is_some() {
            self.modal = None;
            window.focus(&self.focus_handle);
            cx.notify();
            return;
        }
        let mut changed = false;
        if self.log_selection_anchor.is_some() {
            self.log_selection_anchor = None;
            self.log_selection_end = None;
            self.log_dragging_selection = false;
            changed = true;
        }
        if self.fs_read_sel_anchor.is_some() {
            self.fs_read_sel_anchor = None;
            self.fs_read_sel_end = None;
            self.fs_read_dragging = false;
            changed = true;
        }
        if self.fs_show_new_entry {
            self.fs_show_new_entry = false;
            changed = true;
        }
        if changed {
            cx.notify();
        }
    }

    pub fn on_copy_selection(&mut self, _: &CopySelection, _: &mut Window, cx: &mut Context<Self>) {
        if self.modal.is_some() {
            return;
        }
        match self.screen {
            Screen::Project => match self.active_project_tab {
                ProjectTab::Terminal => {
                    if !self.filtered_log_indices.is_empty() {
                        self.copy_filtered_logs(cx);
                    }
                }
                ProjectTab::Files if !self.fs_editing && self.fs_selected_file.is_some() => {
                    self.copy_fs_read_selection(cx);
                }
                _ => {}
            },
            Screen::Snippets => {
                if let Some(body) = self.selected_snippet.as_ref().map(|d| d.body.clone()) {
                    self.copy_text_with_toast(body, "snippets.copied", cx);
                }
            }
            _ => {}
        }
    }

    pub fn on_save_active(&mut self, _: &SaveActive, _: &mut Window, cx: &mut Context<Self>) {
        if self.modal.is_some() || self.screen != Screen::Project {
            return;
        }
        match self.active_project_tab {
            ProjectTab::Files if self.fs_editing => self.save_active_file(cx),
            ProjectTab::Config => self.trigger_save_toml(cx),
            _ => {}
        }
    }

    pub fn on_editor_undo(&mut self, _: &EditorUndo, _: &mut Window, cx: &mut Context<Self>) {
        if self.modal.is_some() || self.screen != Screen::Project {
            return;
        }
        match self.active_project_tab {
            ProjectTab::Files if self.fs_editing => self.undo_fs_editor(cx),
            ProjectTab::Config => self.undo_config_editor(cx),
            _ => {}
        }
    }

    pub fn on_editor_redo(&mut self, _: &EditorRedo, _: &mut Window, cx: &mut Context<Self>) {
        if self.modal.is_some() || self.screen != Screen::Project {
            return;
        }
        match self.active_project_tab {
            ProjectTab::Files if self.fs_editing => self.redo_fs_editor(cx),
            ProjectTab::Config => self.redo_config_editor(cx),
            _ => {}
        }
    }

    pub fn on_focus_next(&mut self, _: &FocusNext, window: &mut Window, _: &mut Context<Self>) {
        window.focus_next();
    }

    pub fn on_focus_prev(&mut self, _: &FocusPrev, window: &mut Window, _: &mut Context<Self>) {
        window.focus_prev();
    }

    pub fn on_root_key_down(
        &mut self,
        ev: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(self.modal, Some(ModalKind::CommandPalette { .. })) {
            let len = self.palette_items(cx).len();
            if len > 0 {
                if let Some(ModalKind::CommandPalette { selected_index }) = &mut self.modal {
                    match ev.keystroke.key.as_str() {
                        "down" => {
                            *selected_index = (*selected_index + 1) % len;
                            cx.notify();
                        }
                        "up" => {
                            *selected_index = (*selected_index + len - 1) % len;
                            cx.notify();
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    pub fn project_isolation_mode(&self, project: &Project) -> DefaultMode {
        if project.trust_level == TrustLevel::Blocked {
            DefaultMode::ReadOnly
        } else if project.trust_level == TrustLevel::Trusted {
            DefaultMode::Host
        } else if self.sandbox.as_ref().is_some_and(|s| s.available) {
            DefaultMode::Sandbox
        } else {
            DefaultMode::ReadOnly
        }
    }
}

fn leading_whitespace(line: &str) -> &str {
    let end = line
        .char_indices()
        .find(|(_, c)| *c != ' ' && *c != '\t')
        .map(|(i, _)| i)
        .unwrap_or(line.len());
    &line[..end]
}

fn apply_multiline_paste(
    lines: &mut Vec<String>,
    idx: usize,
    sel: std::ops::Range<usize>,
    raw: &str,
) -> (usize, usize) {
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    let parts: Vec<&str> = normalized.split('\n').collect();
    if parts.is_empty() || idx >= lines.len() {
        return (idx, sel.start);
    }
    let cur = lines[idx].clone();
    let mut start = sel.start.min(cur.len());
    while start > 0 && !cur.is_char_boundary(start) {
        start -= 1;
    }
    let mut end = sel.end.min(cur.len());
    while end > 0 && !cur.is_char_boundary(end) {
        end -= 1;
    }
    let before = &cur[..start];
    let after = &cur[end..];
    if parts.len() == 1 {
        lines[idx] = format!("{before}{}{after}", parts[0]);
        return (idx, start + parts[0].len());
    }
    lines[idx] = format!("{before}{}", parts[0]);
    let last_part = parts[parts.len() - 1];
    for (offset, mid) in parts[1..parts.len() - 1].iter().enumerate() {
        lines.insert(idx + 1 + offset, (*mid).to_string());
    }
    let final_idx = idx + parts.len() - 1;
    lines.insert(final_idx, format!("{last_part}{after}"));
    (final_idx, last_part.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leading_whitespace_preserves_spaces_and_tabs() {
        assert_eq!(leading_whitespace("    let x = 1;"), "    ");
        assert_eq!(leading_whitespace("\t\tfoo"), "\t\t");
        assert_eq!(leading_whitespace("plain"), "");
    }

    #[test]
    fn apply_multiline_paste_splits_and_places_cursor() {
        let mut lines = vec!["let a = 1;".to_string(), "let b = 2;".to_string()];
        let (idx, cursor) = apply_multiline_paste(&mut lines, 0, 8..9, "10\nlet mid = 20;\n30");
        assert_eq!(idx, 2);
        assert_eq!(cursor, 2);
        assert_eq!(
            lines,
            vec!["let a = 10", "let mid = 20;", "30;", "let b = 2;"]
        );
    }
}
