# Feature boundaries for loc.py: `[feature]`, then `oracle` / `port` with globs relative to
# codex-rs/ (`**` any depth, `!glob` removes, `file.rs::name` the item `fn name` only).
# A boundary is the code a user-visible function needs on that side: the oracle's widgets and
# its chatwidget glue; the port's UI, core model and host code for it. Shared infrastructure
# (app shell, protocol, theme) is outside every feature but the totals.

[all]
oracle tui/src/** tui/tests/**
port   tui-rtwk/src/** tui-rtwk/core/src/** tui-rtwk/host/src/** tui-rtwk/tests/** tui-rtwk/core/tests/**

# Session as design v1 counted it (§6c): the chat page with its bottom pane and transcript.
[session]
oracle tui/src/chatwidget.rs tui/src/chatwidget/** tui/src/bottom_pane/** tui/src/transcript_view.rs
       tui/src/transcript_view/**
port   tui-rtwk/src/pages/session/** tui-rtwk/src/widgets/finder.rs tui-rtwk/src/widgets/thread_ui.rs
       tui-rtwk/src/widgets/composer_draft.rs tui-rtwk/src/widgets/composer_draft/**
       tui-rtwk/src/widgets/directives.rs tui-rtwk/core/src/kit/vim/** tui-rtwk/core/src/screens/chat.rs
       tui-rtwk/core/src/screens/chat/** tui-rtwk/core/src/screens/composer.rs
       tui-rtwk/core/src/screens/composer/** tui-rtwk/core/src/screens/transcript.rs
       tui-rtwk/core/src/screens/transcript/**

# The transcript: the list, follow, find, select, copy modes, prompt header, turn details, the
# Ctrl+T sheet and the static pager (oracle pager_overlay), Markdown copy, inline history.
[transcript]
oracle tui/src/transcript_view.rs tui/src/transcript_view/** tui/src/transcript_mode.rs
       tui/src/transcript_reflow.rs tui/src/pager_overlay.rs tui/src/pager_overlay/** tui/src/markdown_copy.rs
       tui/src/markdown_copy/** tui/src/insert_history.rs
port   tui-rtwk/src/pages/session/transcript/** tui-rtwk/src/pages/session/transcript_pane.rs
       tui-rtwk/src/pages/session/transcript_activity.rs tui-rtwk/src/pages/session/transcript_header.rs
       tui-rtwk/src/widgets/finder.rs tui-rtwk/core/src/screens/transcript.rs
       tui-rtwk/core/src/screens/transcript/**

# The history cells and their renderers (markdown, diff, exec). The port's /status card view
# (cells/status) is in [status].
[cells]
oracle tui/src/history_cell/** tui/src/exec_cell/** tui/src/markdown_render.rs tui/src/markdown_render/**
       tui/src/markdown.rs tui/src/markdown_stream.rs tui/src/markdown_text_merge.rs tui/src/diff_render.rs
       tui/src/diff_model.rs
port   tui-rtwk/src/pages/session/cells/** !tui-rtwk/src/pages/session/cells/status/**
       tui-rtwk/core/src/screens/cells.rs tui-rtwk/core/src/screens/cells/**
       tui-rtwk/src/widgets/markdown.rs tui-rtwk/src/widgets/markdown/**

# The renderers alone: what rtwk-rich (MarkdownView, DiffView, math, mermaid) replaces.
[cells_renderers]
oracle tui/src/markdown_render.rs tui/src/markdown_render/** tui/src/markdown.rs tui/src/markdown_stream.rs
       tui/src/markdown_text_merge.rs tui/src/diff_render.rs tui/src/diff_model.rs
port   tui-rtwk/src/widgets/markdown.rs tui-rtwk/src/widgets/markdown/** tui-rtwk/src/pages/session/cells/markdown.rs
       tui-rtwk/src/pages/session/cells/citation.rs

# The cells without the renderers: what each kind of history item shows.
[cells_items]
oracle tui/src/history_cell/** tui/src/exec_cell/**
port   tui-rtwk/src/pages/session/cells/** !tui-rtwk/src/pages/session/cells/status/**
       !tui-rtwk/src/pages/session/cells/markdown.rs !tui-rtwk/src/pages/session/cells/citation.rs
       tui-rtwk/core/src/screens/cells.rs tui-rtwk/core/src/screens/cells/**

# The composer: editor, draft elements, history, paste, vim (popups apart).
[composer]
oracle tui/src/bottom_pane/chat_composer.rs tui/src/bottom_pane/chat_composer/**
       !tui/src/bottom_pane/chat_composer/sparkle.rs !tui/src/bottom_pane/chat_composer/sparkle_field.rs
       !tui/src/bottom_pane/chat_composer/passive_hints.rs !tui/src/bottom_pane/chat_composer/footer_state.rs
       tui/src/bottom_pane/chat_composer_history.rs tui/src/bottom_pane/chat_composer_history/**
       tui/src/bottom_pane/textarea.rs tui/src/bottom_pane/textarea/** tui/src/bottom_pane/paste_burst.rs
port   tui-rtwk/src/pages/session/composer/** !tui-rtwk/src/pages/session/composer/mentions.rs
       !tui-rtwk/src/pages/session/composer/suggest.rs tui-rtwk/src/widgets/composer_draft.rs
       tui-rtwk/src/widgets/composer_draft/** tui-rtwk/core/src/kit/vim/** tui-rtwk/core/src/kit/paste.rs
       tui-rtwk/core/src/kit/paste_burst.rs tui-rtwk/core/src/kit/history.rs
       tui-rtwk/core/src/screens/composer.rs tui-rtwk/core/src/screens/composer/**

# The composer's popups: slash commands, file search, skills, mentions.
[composer_popups]
oracle tui/src/bottom_pane/command_popup.rs tui/src/bottom_pane/file_search_popup.rs
       tui/src/bottom_pane/skill_popup.rs tui/src/bottom_pane/mentions_v2/**
port   tui-rtwk/src/pages/session/popovers/** tui-rtwk/src/pages/session/popup.rs
       tui-rtwk/src/pages/session/composer/mentions.rs tui-rtwk/src/pages/session/composer/suggest.rs
       tui-rtwk/core/src/kit/mentions/**

# The footer under the composer: hints, indicators, status line, effort, shortcut hud, the
# composer's sparkle and passive hints (the port draws them in footer/; v1 left them out of the
# oracle side, which made the footer look 125 %).
[footer]
oracle tui/src/bottom_pane/footer.rs tui/src/bottom_pane/status_line.rs tui/src/bottom_pane/status_line_style.rs
       tui/src/bottom_pane/effort_status_line.rs tui/src/bottom_pane/effort_ignition.rs
       tui/src/bottom_pane/effort_ignition_styles.rs tui/src/bottom_pane/shortcut_hud.rs
       tui/src/bottom_pane/unified_exec_footer.rs tui/src/footer_hint.rs tui/src/status_indicator_widget.rs
       tui/src/status_indicator_widget/** tui/src/bottom_pane/chat_composer/sparkle.rs
       tui/src/bottom_pane/chat_composer/sparkle_field.rs tui/src/bottom_pane/chat_composer/passive_hints.rs
       tui/src/bottom_pane/chat_composer/footer_state.rs
port   tui-rtwk/src/pages/session/footer/** !tui-rtwk/src/pages/session/footer/safety.rs
       !tui-rtwk/src/pages/session/footer/safety/** tui-rtwk/src/widgets/status_line.rs
       tui-rtwk/src/widgets/composer_sparkle.rs

# The menus of a live safety check and a stopped conversation (the port keeps them in footer/).
[safety_menus]
oracle tui/src/chatwidget/safety_recourse.rs tui/src/chatwidget/safety_recourse/**
port   tui-rtwk/src/pages/session/footer/safety.rs tui-rtwk/src/pages/session/footer/safety/**

# The page glue: the chat widget's state, key routing, bottom pane, queue, questions.
[session_glue]
oracle tui/src/chatwidget.rs tui/src/chatwidget/input_flow.rs tui/src/chatwidget/input_queue.rs
       tui/src/chatwidget/interaction.rs tui/src/bottom_pane/mod.rs tui/src/bottom_pane/view_stack.rs
       tui/src/bottom_pane/bottom_pane_view.rs
port   tui-rtwk/src/pages/session/session/** tui-rtwk/src/pages/session/session_page.rs
       tui-rtwk/src/pages/session/key_actions/** tui-rtwk/src/pages/session/keys.rs
       tui-rtwk/src/pages/session/mod.rs tui-rtwk/src/pages/session/actions.rs tui-rtwk/src/widgets/thread_ui.rs
       tui-rtwk/src/widgets/directives.rs tui-rtwk/core/src/screens/chat.rs tui-rtwk/core/src/screens/chat/**

# /rename: the prompt, the set, the guard, the suggested title. The oracle's app/thread_title.rs
# also generates the automatic title of a new thread, which the port does not have: only the
# suggestion's functions count (the port's threads/naming/title.rs has the same five), with the
# set request and the name update (the `SetThreadName` match arm, ~10 lines, is not a fn: uncounted).
# The port side is the files the rename owns (`rename-native`: no `impl Feature`: the thread's
# naming, the app's title run, the UI dialog); what it added to shared files (a variant, an arm, a
# field) is counted by the diff, see docs/rtwk-port/research/slices/rename.md.
[rename]
oracle tui/src/chatwidget/interaction.rs::show_rename_prompt
       tui/src/chatwidget/interaction.rs::ensure_thread_rename_allowed
       tui/src/chatwidget.rs::clear_thread_rename_block tui/src/chatwidget.rs::set_thread_rename_block_message
       tui/src/app/thread_title.rs::suggest_thread_name tui/src/app/thread_title.rs::thread_title_output_schema
       tui/src/app/thread_title.rs::thread_title_instructions
       tui/src/app/thread_title.rs::recent_conversation_messages
       tui/src/app/thread_title.rs::recent_conversation_thread_title_prompt
       tui/src/app/thread_title.rs::parse_thread_title tui/src/app_server_session.rs::thread_set_name
       tui/src/chatwidget/session_flow.rs::on_thread_name_updated tui/src/chatwidget/session_flow.rs::display_thread_name
port   tui-rtwk/core/src/threads/naming.rs tui-rtwk/core/src/threads/naming/** tui-rtwk/core/src/app/naming.rs
       tui-rtwk/src/pages/session/rename.rs

# /status: the status card. The boundary is the card's own files (the snapshot, the owners of its
# data, the view); the command and its one reader (`app/session.rs` `status_command`, `status_snapshot`),
# the transcript accessors (`threads/status.rs`) and the copy wishes sit in shared files and are counted
# apart (docs/rtwk-port/research/slices/status.md section 3, slice S3).
[status]
oracle tui/src/status/**
port   tui-rtwk/core/src/screens/status.rs tui-rtwk/core/src/screens/status/**
       tui-rtwk/src/pages/session/cells/status/**

# The core feature framework (registration, cx, lifecycle, surfaces, verbs): the port's own
# layer, which the oracle does not have; its oracle counterpart is slash dispatch and app events.
[feature_framework]
oracle tui/src/chatwidget/slash_dispatch.rs tui/src/app_event.rs tui/src/app_event_sender.rs
port   tui-rtwk/core/src/features/framework.rs tui-rtwk/core/src/features/cx.rs
       tui-rtwk/core/src/features/mod.rs tui-rtwk/core/src/features/lifecycle.rs
       tui-rtwk/core/src/features/surface.rs tui-rtwk/core/src/features/verb.rs tui-rtwk/src/features/mod.rs
       tui-rtwk/src/features/prompt.rs

# Text the port re-derives for selection, find and copy of items that are not mounted (the
# texts of MarkdownView / cells written again from the model): a cost of gap P2 (lazy-region).
[unmounted_text]
port   tui-rtwk/src/pages/session/transcript/item_text.rs tui-rtwk/src/pages/session/transcript/markdown_text.rs
       tui-rtwk/src/pages/session/transcript/row_text.rs

# String tables: the port keeps every user-visible word in strings.rs tables (l10n); the oracle
# writes them inline, where they are part of the lines counted above.
[string_tables]
port   tui-rtwk/src/**/strings.rs tui-rtwk/src/l10n/** tui-rtwk/src/oracle_strings/**
