# Существующие падения шардов /status, /rename и Footer на claude/tui-rtwk 4137e3dbe (2026-11-29)

Проверено архитектором после вливания slice-status. Дерево 4137e3dbe равно дереву codex/slice-status 36ed306f2 (08324e28c); прогон в worktree slice-status, т.к. в основном checkout build-скрипт test-mods держит устаревший путь rev-r3-b16 (среда, не код).

- rules 192/192; core status/limits/copy/rename_prompt/slash_door/queue/adr003 150/150; страницы status/cells/slash_rename 258/258; oracle rename+guards 12/12.
- oracle status, chat_status_1..3, usage, pane_footer_1..2: 357 из 383; 26 непройденных ниже — тот же набор, что на базе до среза (rename-native 55b03556c): 0 новых, 0 исправленных. Это kit::pending (G48, S16 pager, перепин 0.172, G73 и др.), а не паритет: отсутствие новых падений не означает полного паритета.

- `chat_status_2::built_in_statusline_accepts_a_second_enter`
- `chat_status_2::chatwidget_markdown_code_blocks_vt100_snapshot`
- `chat_status_2::chatwidget_tall`
- `chat_status_3::details_overflow_adds_ellipsis`
- `chat_status_3::missing_project_root_uses_different_status_and_title_preview_sources`
- `chat_status_3::static_bidi_headers_only_schedule_clock_ticks_without_progress`
- `chat_status_3::status_line_setup_popup_cloud_hides_create`
- `chat_status_3::status_line_setup_popup_live_only_snapshot`
- `chat_status_3::statusline_resource_requires_one_matching_json_text_item`
- `pane_footer_1::activity_shortcut_help_follows_runtime_binding`
- `pane_footer_1::focus_startup_work_and_configuration_do_not_extend_a_started_deadline`
- `pane_footer_1::native_status_wraps_links_within_the_host_budget`
- `pane_footer_1::shortcut_help_stays_above_the_prompt_and_bottom_status`
- `pane_footer_1::slash_popup_preserves_footer_and_selection_style`
- `pane_footer_1::status_line_keeps_the_caret_anchored_while_typing`
- `pane_footer_2::arabic_prefix_keeps_link_on_the_painted_cells_at_exact_fit_and_overflow`
- `pane_footer_2::clipboard_image_undo_preserves_buffered_typing`
- `pane_footer_2::clipped_links_keep_their_cells_after_a_halfwidth_katakana_grapheme`
- `pane_footer_2::footer_snapshots`
- `pane_footer_2::light_status_line_corrects_pale_custom_theme_colors`
- `pane_footer_2::long_url_like_message_does_not_expand_into_wrapped_ellipsis_rows`
- `pane_footer_2::oversized_preview_url_visual_wrap_matches_the_oracle`
- `pane_footer_2::status_line_theme_colors_at_limited_color_depths`
- `status::status_snapshot_wraps_halfwidth_kana_in_narrow_terminal`
- `status::transcript_overlay_remeasures_status_after_rate_limit_refresh`
- `usage::resize_keeps_visible_weekly_selection_and_respects_manual_scroll`
