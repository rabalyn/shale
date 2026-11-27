# Spec: Notification center (NOTIF)

**IS NOW** = true of the code today (⚠ = known defect, described as it behaves) ·
**SHOULD BE** = agreed target. Format: [ADR-0001](../decisions/0001-spec-driven-development.md).
Design: [ADR-0046](../decisions/0046-notification-center.md). The Matrix chat source follows once `dev/matrix` has landed (#797, #805).
Chat (Matrix) and the focus timer are sources too; they are specced with their own work.
Sounds and do not disturb (#807) are at the end.

## Bus (NOTIF)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| NOTIF-001 | Every notification enters through the single entry point `Notifier::post`; no other code creates one. | IS NOW | `Notifier::post` | `notify/tests.rs::notif_001_a_posted_item_is_delivered_to_the_list_and_the_banner_with_its_fields` |
| NOTIF-002 | An incoming item carries its source, its place (account and folder, feed, calendar, note or room name), an optional sender, an optional title, a target and a dedup key. | IS NOW | `Incoming` | `notify/tests.rs::notif_001_a_posted_item_is_delivered_to_the_list_and_the_banner_with_its_fields` |
| NOTIF-003 | An item whose key was seen in the last 30 days is dropped, also after a restart. | IS NOW | `Notifier::post`, `notify/store.rs` | `notify/tests.rs::notif_003_a_key_seen_in_the_last_30_days_is_dropped_also_after_a_restart` |
| NOTIF-004 | An item of a source whose `enabled` is off is dropped. | IS NOW | `Notifier::post` | `notify/tests.rs::notif_004_an_item_of_a_source_that_is_off_is_dropped` |
| NOTIF-005 | With `min_minutes` 0 every item is delivered at once; with N more than 0 the first item is delivered at once and later items of that source are held until N minutes have passed since the last delivery. | IS NOW | `Notifier::post`, `Notifier::tick` | `notify/tests.rs::notif_005_the_first_item_comes_at_once_and_later_ones_wait_for_the_quiet_time`, `notify/tests.rs::notif_005_zero_minutes_delivers_every_item_at_once` |
| NOTIF-006 | The items held during a quiet time that belong to one place are delivered as one notification that names the count and the place ("5 new mails in INBOX (Work)"); one held item is delivered as itself. | IS NOW | `notify::bundle` | `notify/tests.rs::notif_006_held_items_of_one_place_become_one_notification_and_a_single_one_stays_single` |
| NOTIF-007 | The quiet time of one source never holds back another source. | IS NOW | `Notifier::post` | `notify/calendar_tests.rs::notif_007_the_quiet_time_of_tasks_never_holds_back_a_calendar_reminder` |
| NOTIF-008 | An item whose place is showing in the active tab while the window has the system's focus is dropped: it is neither delivered nor listed; with the window unfocused or another tab active it is delivered. | IS NOW | `ShaleApp::notify_post`, `notify::showing` | `notify/tests.rs::notif_008_an_item_in_view_with_the_window_focused_is_dropped_and_listed_nowhere`, `notify/tests.rs::notif_008_the_task_list_shown_in_the_focused_window_gets_no_ping_for_tasks` |
| NOTIF-009 | While items are held, the bus requests a repaint at the end of the quiet time, so they are delivered without input. | IS NOW | `Notifier::tick`, `ShaleApp::notify_tick` | `notify/tests.rs::notif_005_the_first_item_comes_at_once_and_later_ones_wait_for_the_quiet_time` |

## Privacy (NOTIF)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| NOTIF-011 | A notification and its list entry hold only the source, account, place, sender or author name and a title; never a message body, post text or decrypted text. | IS NOW | `Notification`, `notify::clean` | `notify/tests.rs::notif_011_an_entry_holds_only_its_fields_and_the_text_is_cut_to_80_characters` |
| NOTIF-012 | A title is cut to 80 characters. | IS NOW | `notify::cut` | `notify/tests.rs::notif_011_an_entry_holds_only_its_fields_and_the_text_is_cut_to_80_characters` |
| NOTIF-013 | The recent list's file holds only the fields of NOTIF-011 plus the time, the read flag and the dedup key; a key is built from ids, dates and hashes, never from message, post or task text. | IS NOW | `notify/store.rs` | `notify/tests.rs::notif_011_an_entry_holds_only_its_fields_and_the_text_is_cut_to_80_characters` |
| NOTIF-014 | Every delivered notification goes through the single `deliver` step, the one place where a backend of the system can be added later under NOTIF-011. | IS NOW | `Notifier::deliver` | `notify/tests.rs::notif_001_a_posted_item_is_delivered_to_the_list_and_the_banner_with_its_fields` |

## Recent list (NOTIF)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| NOTIF-021 | Delivered notifications are kept in a list in `notifications.json` in the device-local data dir, shared by all vaults and never inside a vault. | IS NOW | `notify/store.rs` | `notify/tests.rs::notif_021_the_list_is_a_file_in_the_data_dir_that_keeps_the_read_state_and_survives_a_bad_file` |
| NOTIF-022 | The list holds at most 200 entries and drops entries older than 30 days; the oldest go first. | IS NOW | `Recent::prune` | `notify/tests.rs::notif_022_the_list_keeps_200_entries_and_30_days` |
| NOTIF-023 | The file is versioned and written atomically; a missing or unreadable file gives an empty list without an error. | IS NOW | `notify/store.rs` | `notify/tests.rs::notif_021_the_list_is_a_file_in_the_data_dir_that_keeps_the_read_state_and_survives_a_bad_file` |
| NOTIF-024 | A new entry is unread; opening it or "Mark all read" marks it read, and the state survives a restart. | IS NOW | `Notifier::mark_read` | `notify/tests.rs::notif_021_the_list_is_a_file_in_the_data_dir_that_keeps_the_read_state_and_survives_a_bad_file` |
| NOTIF-025 | The status bar shows a bell with the number of unread notifications; with none unread it shows no count. | IS NOW | `ShaleApp::notify_bell` | `notify/tests.rs::notif_025_the_bell_counts_the_unread_and_its_popup_opens_the_item_and_reads_it` |
| NOTIF-026 | A click on the bell opens a popup listing the entries newest first, unread ones in bold. | IS NOW | `ShaleApp::paint_notify_popup` | `notify/tests.rs::notif_025_the_bell_counts_the_unread_and_its_popup_opens_the_item_and_reads_it` |
| NOTIF-027 | A click on an entry in the popup opens its target and marks it read. | IS NOW | `ShaleApp::notify_open` | `notify/tests.rs::notif_025_the_bell_counts_the_unread_and_its_popup_opens_the_item_and_reads_it` |
| NOTIF-028 | "Mark all read" in the popup marks every entry read; "Clear" removes every entry. | IS NOW | `Notifier::mark_all_read`, `Notifier::clear` | `notify/tests.rs::notif_028_mark_all_read_reads_everything_and_clear_empties_the_list` |

## Banner (NOTIF)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| NOTIF-031 | A delivered notification shows a card in the bottom right corner above the toasts. | IS NOW | `ShaleApp::paint_banners` | `notify/tests.rs::notif_031_a_banner_shows_for_eight_seconds_opens_on_a_click_and_a_cross_only_dismisses_it` |
| NOTIF-032 | The card disappears by itself after about 8 seconds. | IS NOW | `ShaleApp::paint_banners` | `notify/tests.rs::notif_031_a_banner_shows_for_eight_seconds_opens_on_a_click_and_a_cross_only_dismisses_it` |
| NOTIF-033 | A click on the card opens the target and marks the entry read; the cross dismisses the card and leaves the entry in the list. | IS NOW | `ShaleApp::paint_banners` | `notify/tests.rs::notif_031_a_banner_shows_for_eight_seconds_opens_on_a_click_and_a_cross_only_dismisses_it` |
| NOTIF-034 | Several cards stack and none covers the status bar's bell. | IS NOW | `ShaleApp::paint_banners` | `notify/tests.rs::notif_031_a_banner_shows_for_eight_seconds_opens_on_a_click_and_a_cross_only_dismisses_it` |

## Opening (NOTIF)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| NOTIF-041 | Opening a notification goes through the existing actions of the app, not through code of its own per source. | IS NOW | `ShaleApp::notify_open_actions` | `notify/tests.rs::notif_025_the_bell_counts_the_unread_and_its_popup_opens_the_item_and_reads_it`, `notify/tests.rs::notif_042_an_open_tab_of_the_target_is_reused_and_else_a_new_one_opens` |
| NOTIF-042 | When a tab of the target's view is open it is reused; otherwise a new tab opens. | IS NOW | `ShaleApp::notify_open_actions` | `notify/tests.rs::notif_042_an_open_tab_of_the_target_is_reused_and_else_a_new_one_opens` |
| NOTIF-043 | A mail notification opens that message in its folder (looked up by its local id when it is clicked; when the index no longer has it, its folder opens); a bundle of mails opens the folder. | IS NOW | `ShaleApp::notify_open_actions`, `Action::OpenMailFolder` | `notify/mail_tests.rs::notif_043_a_mail_notification_opens_that_message_and_falls_back_to_its_folder`, `notify/mail_tests.rs::notif_043_mail_in_the_quiet_time_becomes_one_bundle_of_the_folder_and_a_click_opens_the_folder` |
| NOTIF-044 | A feed notification opens that post, looked up again in the feed when it is opened (the feed when the post is gone, and for a follow); a bundle opens the feed, in its tab when one shows it. The Feeds tab of that feed in the active tab of the focused window counts as showing it. | IS NOW | `ShaleApp::feeds_open_actions`, `ShaleApp::open_feed_reusing_tab`, `Action::OpenFeed`, `showing` | `notify/feeds_tests.rs::notif_044_a_feed_notification_opens_its_post_and_a_bundle_opens_the_feed_in_its_tab`, `notify/feeds_tests.rs::notif_044_the_feeds_tab_of_that_feed_in_the_active_tab_counts_as_showing_it` |
| NOTIF-045 | A calendar notification opens that occurrence of the event. | IS NOW | `ShaleApp::notify_open_actions`, `ShaleApp::calendar_occurrence` | `notify/calendar_tests.rs::notif_045_a_calendar_notification_opens_that_occurrence_and_a_moved_one_opens_the_view` |
| NOTIF-046 | A task notification opens the note at the task's line; a bundle of tasks opens the Tasks view. | IS NOW | `ShaleApp::notify_open_actions` | `notify/tests.rs::notif_025_the_bell_counts_the_unread_and_its_popup_opens_the_item_and_reads_it`, `notify/tests.rs::notif_074_tasks_due_today_or_overdue_make_one_item_or_one_bundle_and_done_ones_none` |

## Shortcuts (NOTIF)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| NOTIF-051 | A global shortcut opens the newest unread notification and marks it read; with none unread nothing happens. | IS NOW | `ShaleApp::notify_keys` | `notify/tests.rs::notif_051_the_newest_unread_the_cycle_and_dismiss_all`, `notify/tests.rs::notif_054_the_three_shortcuts_are_commands_with_free_keys_and_do_their_work` |
| NOTIF-052 | A global shortcut cycles to the next unread notification, from the newest to older ones, then back to the newest. | IS NOW | `Notifier::next_unread` | `notify/tests.rs::notif_051_the_newest_unread_the_cycle_and_dismiss_all` |
| NOTIF-053 | A global shortcut dismisses every banner and marks every entry read. | IS NOW | `Notifier::dismiss_all` | `notify/tests.rs::notif_051_the_newest_unread_the_cycle_and_dismiss_all`, `notify/tests.rs::notif_054_the_three_shortcuts_are_commands_with_free_keys_and_do_their_work` |
| NOTIF-054 | The three shortcuts are rebindable commands, listed in the keymap, and clash with no other binding. | IS NOW | `keys::Action::NotifyOpenNewest`, `NotifyNext`, `NotifyDismissAll` | `notify/tests.rs::notif_054_the_three_shortcuts_are_commands_with_free_keys_and_do_their_work` |

## Settings (NOTIF)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| NOTIF-061 | Settings has a tab "Notifications" with, for every source, an on/off box and "at most every N minutes". | IS NOW | `settings/notifications.rs` | `notify/tests.rs::notif_061_the_notifications_tab_lists_every_source_and_a_change_applies_at_once` |
| NOTIF-062 | The defaults are: calendar 0 minutes, tasks 0, mail 15, feeds 60, timer 0, all on. | IS NOW | `notify::NotifyConfig` | `notify/tests.rs::notif_062_every_source_is_on_by_default_with_its_own_quiet_time` |
| NOTIF-063 | The settings are stored in the config as `notifications.<source>` with `enabled` and `min_minutes`; an unknown or missing key falls back to the default. | IS NOW | `notify::NotifyConfig` | `notify/tests.rs::notif_063_the_settings_are_notifications_source_enabled_and_min_minutes_with_defaults` |
| NOTIF-064 | A change in the tab takes effect at once, without a restart. | IS NOW | `ShaleApp::notify_tick` | `notify/tests.rs::notif_061_the_notifications_tab_lists_every_source_and_a_change_applies_at_once` |
| NOTIF-065 | The Tasks source is on by default, with 0 minutes. | IS NOW | `notify::NotifyConfig` | `notify/tests.rs::notif_063_the_settings_are_notifications_source_enabled_and_min_minutes_with_defaults` |

## Tasks (NOTIF)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| NOTIF-071 | On opening a vault and when the local day changes, every open task with a due date of today or earlier posts one item. | IS NOW | `notify/tasks.rs` | `notify/tests.rs::notif_071_opening_a_vault_posts_its_tasks_due_today_in_local_time_once_a_day`, `notify/tests.rs::notif_071_one_due_task_is_posted_as_itself` |
| NOTIF-072 | The day is the local day, not UTC. | IS NOW | `notify/tasks.rs` | `notify/tests.rs::notif_071_opening_a_vault_posts_its_tasks_due_today_in_local_time_once_a_day` |
| NOTIF-073 | The key of a task item holds the note path, a hash of the task text, the due date and the day, so a task pings once a day at most. | IS NOW | `notify::tasks::items` | `notify/tests.rs::notif_073_the_key_of_a_task_holds_the_note_a_hash_the_due_date_and_the_day_and_never_its_text` |
| NOTIF-074 | Tasks that came in together on one day are bundled as "N tasks due today, M overdue" targeting the Tasks view; a single task targets its line. | IS NOW | `notify::tasks::items` | `notify/tests.rs::notif_074_tasks_due_today_or_overdue_make_one_item_or_one_bundle_and_done_ones_none` |
| NOTIF-075 | A done task posts nothing. | IS NOW | `notify::tasks::items` | `notify/tests.rs::notif_074_tasks_due_today_or_overdue_make_one_item_or_one_bundle_and_done_ones_none` |

## Calendar reminders (NOTIF)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| NOTIF-081 | An occurrence with an alarm posts one item at its start minus the alarm's `before` (an all-day event: from its local midnight), looked up from the current store from 2 days after to 7 days before the start; a cancelled event posts nothing. Shale wakes at the next due reminder, and looks again when the events or the minute change, not in every frame. | IS NOW | `notify::calendar::reminders` | `notify/calendar_tests.rs::notif_081_an_occurrence_with_an_alarm_posts_at_its_start_minus_the_before`, `notify/calendar_tests.rs::notif_086_reminders_ring_while_the_calendar_view_is_closed_and_wake_at_the_exact_time` |
| NOTIF-082 | A reminder that is due less than 10 minutes ago when Shale checks (also after it was closed) posts; an older one does not. | IS NOW | `notify::calendar::reminders` | `notify/calendar_tests.rs::notif_082_a_reminder_less_than_ten_minutes_late_posts_and_an_older_one_does_not`, `notify/calendar_tests.rs::notif_082_a_late_reminder_found_at_the_start_of_the_app_posts_once` |
| NOTIF-083 | The key holds the calendar, the event uid, the occurrence start and the alarm, so a reminder rings once. | IS NOW | `notify::calendar::reminders` | `notify/calendar_tests.rs::notif_083_the_key_holds_the_calendar_the_uid_the_start_and_the_alarm_and_never_text` |
| NOTIF-084 | The title is the event's summary and the place is its calendar; the description and attendees are not shown. | IS NOW | `notify::calendar::reminders` | `notify/calendar_tests.rs::notif_084_the_title_is_the_summary_the_place_the_calendar_and_nothing_else_is_shown` |
| NOTIF-085 | A moved or deleted occurrence posts no reminder for its old time. | IS NOW | `notify::calendar::reminders` | `notify/calendar_tests.rs::notif_085_a_moved_or_deleted_occurrence_posts_nothing_for_its_old_time` |
| NOTIF-086 | Reminders ring while the Calendar view is closed. While the Calendar view is the active tab of the focused window it shows them, so they are not posted (NOTIF-008). | IS NOW | `ShaleApp::calendar_notify_check`, `ShaleApp::notify_tick`, `notify::showing` | `notify/calendar_tests.rs::notif_086_reminders_ring_while_the_calendar_view_is_closed_and_wake_at_the_exact_time`, `notify/calendar_tests.rs::notif_086_the_calendar_view_active_in_the_focused_window_shows_the_reminder_so_it_is_not_posted` |

## Mail (NOTIF)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| NOTIF-091 | New unseen messages that a sync or a check of a watched folder (IDLE) stored in a chosen folder post one item each; the chosen folders are `mail_accounts[].notify_folders` (names as the server spells them or as they read); with none listed, the account's INBOX. | IS NOW | `mail::notice::Fresh::look`, `mail::notice::chosen`, `notify::mail::incoming` | `mail/notice_tests.rs::notif_091_only_unseen_mail_stored_after_the_start_in_the_inbox_is_new_and_only_once`, `mail/notice_tests.rs::notif_091_the_chosen_folders_of_an_account_replace_the_inbox`, `mail/notice_tests.rs::notif_091_a_look_before_the_snapshot_finds_nothing`, `notify/mail_tests.rs::notif_091_with_the_source_off_mail_that_arrives_is_not_held_back_for_later` |
| NOTIF-092 | The key holds the account and the Message-ID (without one: the folder, the UIDVALIDITY and the UID), so a message pings once. | IS NOW | `mail::notice::key` | `mail/notice_tests.rs::notif_092_a_mail_without_a_message_id_is_keyed_by_its_folder_and_uid`, `mail/notice_tests.rs::notif_091_only_unseen_mail_stored_after_the_start_in_the_inbox_is_new_and_only_once` |
| NOTIF-093 | The item shows the folder and account as its place, the sender's name and the subject; for an encrypted mail (PGP/MIME, S/MIME, inline OpenPGP, or one whose structure cannot be read) and for a mail without a file the subject is left out. Never the body. | IS NOW | `mail::notice::Fresh::look` | `mail/notice_tests.rs::notif_093_an_encrypted_mail_has_no_subject_and_neither_has_one_whose_file_is_missing`, `notify/mail_tests.rs::notif_095_new_mail_posts_without_the_mail_tab_and_the_old_inbox_posts_nothing` |
| NOTIF-094 | Mail that was already seen, or that sits in a folder not chosen, posts nothing. | IS NOW | `mail::notice::Fresh::look` | `mail/notice_tests.rs::notif_091_only_unseen_mail_stored_after_the_start_in_the_inbox_is_new_and_only_once` |
| NOTIF-095 | Mail notifications arrive without the Mail tab being open: the automatic sync (MAIL-058) runs without it, and each time the index changes the mail view looks for new mail. A message that is shown in the open folder of the focused Mail tab is dropped by the focus rule (NOTIF-008). | IS NOW | `MailView::look_for_new_mail`, `ShaleApp::mail_notify_tick`, `notify::showing` | `notify/mail_tests.rs::notif_095_new_mail_posts_without_the_mail_tab_and_the_old_inbox_posts_nothing`, `notify/mail_tests.rs::notif_008_mail_of_the_folder_that_is_open_in_the_active_mail_tab_gets_no_ping` |
| NOTIF-096 | The setting `mail_accounts[].notify_folders` lists, per account, the folders that notify (names as the server spells them or as they read); an empty list means the INBOX, and a list holding one empty name means no folder. | IS NOW | `config::MailAccount::notify_folders`, `mail::notice::chosen` | `mail/notice_tests.rs::notif_091_the_chosen_folders_of_an_account_replace_the_inbox`, `mail/notice_tests.rs::notif_098_ticking_folders_writes_the_list_and_the_default_stays_the_inbox` |
| NOTIF-097 | Only mail that arrives while Shale runs is notified: what the index holds when it is opened (or rebuilt) is old, and so is everything the first sync of a folder brings; a restart does not announce the inbox again, a new account does not announce its old mail, and switching the source on does not announce what arrived while it was off. | IS NOW | `mail::notice::Fresh::snapshot`, `MailView::snapshot_fresh` | `mail/notice_tests.rs::notif_091_only_unseen_mail_stored_after_the_start_in_the_inbox_is_new_and_only_once`, `mail/notice_tests.rs::notif_097_the_first_sync_of_a_folder_is_old_mail_and_the_next_mail_is_new`, `notify/mail_tests.rs::notif_091_with_the_source_off_mail_that_arrives_is_not_held_back_for_later` |
| NOTIF-098 | The mail accounts dialog shows a "Notify" box next to each folder of an account, ticked for the chosen folders (the INBOX while the list is empty); ticking writes `notify_folders` and is saved with Done. | IS NOW | `mail::dialog::account_form`, `mail::notice::set_chosen` | `mail/ui_tests.rs::an_account_is_added_in_the_dialog_tested_and_saved_with_its_password_in_the_keyring`, `mail/notice_tests.rs::notif_098_ticking_folders_writes_the_list_and_the_default_stays_the_inbox` |

## Feeds (NOTIF)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| NOTIF-101 | New unread entries of each account's notifications feed (mentions, replies, boosts, likes, follows, …) post one item each: the place is "Notifications" with the account, the author's name (the names of the people for a group) is the sender and the kind ("mentioned you", "replied to you", "boosted your post", …) is the title; never the post text. Only entries that arrive after the feed was first looked at post: what a feed holds at the first look (the first load of a run, or when the source is switched on) is the backlog and posts nothing. | IS NOW | `notify/feeds.rs` (`items`, `baseline`, `ShaleApp::feeds_notify_tick`) | `notify/feeds_tests.rs::notif_101_each_new_unread_notification_is_one_item_with_its_kind_and_author_and_no_post_text`, `notify/feeds_tests.rs::notif_101_a_check_posts_the_new_entries_but_not_the_backlog_and_a_post_pings_once` |
| NOTIF-102 | New posts waiting in a feed that is open in a tab (not the Notifications feed, which posts one item each) post as one bundle of that feed ("3 new posts", the feed's name and the account as the place), unless that feed's tab is the active tab of the focused window (NOTIF-008). | IS NOW | `notify/feeds.rs` (`items`, `ShaleApp::feeds_notify_tick`) | `notify/feeds_tests.rs::notif_102_new_posts_waiting_in_a_feed_open_in_a_tab_are_one_bundle_unless_that_tab_is_in_front` |
| NOTIF-103 | With the source on, each account's notifications feed is loaded and checked in the background every `social_check_minutes`, also without a tab (the setting 0 stops every check, SOC-025); with it off nothing is fetched for notifications. | IS NOW | `ShaleApp::feeds_notify_refs`, `ShaleApp::social_tick` | `notify/feeds_tests.rs::notif_103_the_notifications_feed_is_loaded_and_checked_without_a_tab_only_while_the_source_is_on` |
| NOTIF-104 | The key holds the account and the id of the notification or post (`feed:<account>:<id>`, never text), so an entry pings once. | IS NOW | `notify/feeds.rs` (`key`) | `notify/feeds_tests.rs::notif_101_each_new_unread_notification_is_one_item_with_its_kind_and_author_and_no_post_text`, `notify/feeds_tests.rs::notif_101_a_check_posts_the_new_entries_but_not_the_backlog_and_a_post_pings_once` |

## Focus timer (NOTIF)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| NOTIF-111 | The end of a phase of the focus timer (#799, FOCUS-016) is one item of the source *Timer* ("Focus timer" in Settings → Notifications, on by default, 0 minutes): the place is the preset's name, the title "‹phase› ended — next: ‹phase›" or "‹preset› done" when the preset is through, the key the preset, the phase, the round and the second it ended at (so each end is told once, never text). A click shows the timer's widget. The timer is never "showing" in a tab (NOTIF-008): the item is always delivered. A skip posts nothing. | IS NOW | `focus_timer/ui.rs` (`notification_of`, `focus_phase_ended`), `notify/mod.rs` (`Source::Timer`, `Target::Timer`) | `focus_timer/ui_tests.rs::focus_016_a_phase_end_posts_one_notification_naming_the_preset_and_both_phases_even_with_the_sound_off`, `focus_timer/ui_tests.rs::focus_016_a_click_on_the_notification_shows_the_widget` |

## Sounds (NOTIF, #807)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| NOTIF-121 | Each source except the focus timer can play a sound when one of its notifications is delivered: `notifications.sounds.<source>` (tasks, calendar, feeds, mail) with `sound` (`none`, `chime` or `file`), `sound_file` (an audio file, picked with the one file picker) and `volume` (0.0 to 1.0, default 0.6). The defaults: calendar reminders play the chime, every other source plays nothing. The sound is the chime of `media::chime` or the file, played on a thread of its own; a missing key falls back to its default. | IS NOW | `notify/sound.rs`, `media::chime::play` | `notify/sound_tests.rs::notif_121_every_source_but_the_timer_has_a_sound_setting_and_only_calendar_rings_by_default` |
| NOTIF-122 | The sound is played once per delivered notification, in `Notifier::deliver`: a bundle is one sound, and an item that is dropped (source off, dedup, the focus rule NOTIF-008) or still held in a quiet time makes none. | IS NOW | `Notifier::deliver` | `notify/sound_tests.rs::notif_122_a_delivered_item_plays_once_a_bundle_once_and_a_dropped_one_never` |
| NOTIF-123 | `sound = "file"` without a file, or with a file that does not exist, plays the chime; a file that cannot be decoded, or a machine without a sound card, plays nothing and says nothing. | IS NOW | `notify::sound::tone_of`, `media::chime::play` | `notify/sound_tests.rs::notif_123_a_file_choice_without_a_file_plays_the_chime_and_with_one_the_file` |
| NOTIF-124 | At most one sound is played within 3 seconds of the bus clock, for all sources together; a notification inside that time is still delivered, silently. | IS NOW | `Notifier::deliver` | `notify/sound_tests.rs::notif_124_never_more_than_one_sound_within_three_seconds` |
| NOTIF-125 | The focus timer has no notification sound: it plays its own phase sounds (FOCUS-009, FOCUS-013), so its notification never chimes a second time. The Settings tab shows no sound row for it. | IS NOW | `notify::Source::sound`, `notify/sound.rs` | `notify/sound_tests.rs::notif_125_the_timer_notification_never_plays_a_sound_of_its_own` |

## Do not disturb (NOTIF, #807)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| NOTIF-131 | A do-not-disturb time window: `notifications.dnd.schedule` (default false) with `from` and `to` as local "HH:MM" (defaults 22:00 and 07:00). A window whose `from` is later than its `to` crosses midnight (22:00 to 07:00 holds 23:30 and 06:59, not 07:00 or 12:00); `from` equal to `to`, or a text that is no time, is an empty window. The time is read from the bus clock in local time. | IS NOW | `notify::sound::DndConfig::window_contains`, `Notifier::dnd_on` | `notify/sound_tests.rs::notif_131_a_window_crossing_midnight_holds_its_ends_and_an_empty_or_bad_one_holds_nothing` |
| NOTIF-132 | A manual switch `notifications.dnd.manual` (default false) turns do not disturb on whatever the time. It is a box in the bell's popup and in Settings → Notifications, and the command `global.notify_dnd` (Ctrl+Shift+A, definable, KEY-002). Do not disturb is on when the switch is on or the window is on and contains the time. | IS NOW | `ShaleApp::notify_toggle_dnd`, `keys::Action::NotifyDnd` | `notify/sound_tests.rs::notif_132_the_command_and_the_box_of_the_popup_switch_do_not_disturb`, `notify/sound_tests.rs::notif_131_the_window_and_the_switch_make_do_not_disturb` |
| NOTIF-133 | While do not disturb is on, a delivered notification is listed (unread, counted by the bell) but gets no banner and no sound. Policy, dedup, quiet times and bundles work as before; banners that are showing when it turns on stay until they end. | IS NOW | `Notifier::deliver`, `Notifier::hushed` | `notify/sound_tests.rs::notif_133_while_do_not_disturb_is_on_a_notification_is_only_listed` |
| NOTIF-134 | While do not disturb is on, the bell shows a small mark and its tooltip says so. | IS NOW | `ShaleApp::notify_bell` | `notify/sound_tests.rs::notif_134_the_bell_shows_a_mark_and_the_popup_a_ticked_box_while_do_not_disturb_is_on` |
| NOTIF-135 | `notifications.dnd.calendar_breaks_through` (default false): when true, calendar reminders get their banner and sound also while do not disturb is on. | IS NOW | `Notifier::hushed` | `notify/sound_tests.rs::notif_135_calendar_reminders_can_break_through` |
| NOTIF-136 | Do not disturb concerns notifications only: the sounds of the focus timer's phases (FOCUS-009) and the break overlay are its own settings and stay. | IS NOW | `notify::Source::sound` | `notify/sound_tests.rs::notif_125_the_timer_notification_never_plays_a_sound_of_its_own` |
| NOTIF-137 | A backend of the system (#806) asks the bus, in `deliver`, the same two questions as the banner and the sound: `Notifier::hushed(source)` (do not disturb holds it) and, for a sound of its own, `Notifier::sound_for(source)`; it never decides by itself. | IS NOW | `Notifier::hushed`, `Notifier::sound_for` | `notify/sound_tests.rs::notif_133_while_do_not_disturb_is_on_a_notification_is_only_listed` |

## Settings of sounds and do not disturb (NOTIF, #807)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| NOTIF-141 | Settings → Notifications has, for each source but the timer, a sound row (none, chime or audio file with Browse… and a path, volume, Play), and a "Do not disturb" section with the manual box, the window box with "from" and "to", and "Calendar reminders break through". A change takes effect at once. | IS NOW | `settings/notifications.rs` | `notify/sound_tests.rs::notif_141_the_tab_has_a_sound_row_for_four_sources_and_the_dnd_section` |
| NOTIF-142 | The settings file holds `notifications.sounds.<source>.{sound,sound_file,volume}` and `notifications.dnd.{manual,schedule,from,to,calendar_breaks_through}`, all with descriptions and registry entries. | IS NOW | `notify::NotifyConfig`, `config/text.rs`, `settings/registry.rs` | `notify/sound_tests.rs::notif_142_the_settings_are_notifications_sounds_and_dnd_with_defaults` |
