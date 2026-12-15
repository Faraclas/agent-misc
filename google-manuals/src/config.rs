//! What google-manuals decides, as reviewed with the user: the servers, each manual's hint, the OAuth scopes its
//! sign-in profile asks for, which tools worked in a live test, and the notes the live tests added to descriptions.

/// The variable the manuals send as `Authorization: Bearer ${GOOGLE_WORKSPACE_TOKEN}`: the name of the sign-in
/// profile in utcp's `oauth.toml`.
pub const TOKEN_VAR: &str = "GOOGLE_WORKSPACE_TOKEN";

/// The secret the generated profile reads the OAuth client secret from (Google wants one even from a desktop client).
pub const SECRET_VAR: &str = "GOOGLE_WORKSPACE_CLIENT_SECRET";

/// Google's scopes are URLs under this prefix; `google-tools.json` and this file use the short names.
pub const SCOPE_PREFIX: &str = "https://www.googleapis.com/auth/";

/// One Google Workspace MCP server and its manual.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Product {
    /// `gmail`, `drive`, ...: the `--products` name and the key in `google-tools.json`.
    pub name: &'static str,
    /// The manual's name in utcp.
    pub manual: &'static str,
    /// The few words agents see next to the manual's name (`utcp stage --hint`).
    pub hint: &'static str,
    /// Scopes for every tool (any one of a tool's scopes is enough; `check` verifies each tool is covered).
    pub scopes: &'static [&'static str],
    /// Scopes for the read tools only (`--read-only`).
    pub read_scopes: &'static [&'static str],
}

/// The generally available servers (2026-12-06), in the order the manuals are listed. Classroom and Universal Search
/// are Developer Preview (program membership) and left out.
pub const PRODUCTS: [Product; 9] = [
    Product {
        name: "gmail",
        manual: "google_gmail",
        hint: "Gmail: mail, threads, drafts, labels, filters",
        scopes: &[
            "gmail.readonly",
            "gmail.compose",
            "gmail.modify",
            "gmail.settings.basic",
        ],
        read_scopes: &["gmail.readonly"],
    },
    Product {
        name: "drive",
        manual: "google_drive",
        hint: "Google Drive: files, search, sharing, comments",
        scopes: &["drive", "drive.readonly"],
        read_scopes: &["drive.readonly"],
    },
    Product {
        name: "docs",
        manual: "google_docs",
        hint: "Google Docs: read and edit documents",
        scopes: &["documents"],
        read_scopes: &["documents.readonly"],
    },
    Product {
        name: "sheets",
        manual: "google_sheets",
        hint: "Google Sheets: spreadsheets, values, formulas",
        scopes: &["spreadsheets"],
        read_scopes: &["spreadsheets.readonly"],
    },
    Product {
        name: "slides",
        manual: "google_slides",
        hint: "Google Slides: read and edit presentations",
        scopes: &["presentations"],
        read_scopes: &["presentations.readonly"],
    },
    Product {
        name: "calendar",
        manual: "google_calendar",
        hint: "Google Calendar: events, calendars, free time",
        scopes: &[
            "calendar.calendarlist.readonly",
            "calendar.events.freebusy",
            "calendar.events",
        ],
        read_scopes: &[
            "calendar.calendarlist.readonly",
            "calendar.events.freebusy",
            "calendar.events.readonly",
        ],
    },
    Product {
        name: "chat",
        manual: "google_chat",
        hint: "Google Chat: spaces, messages, direct messages",
        scopes: &[
            "chat.spaces.readonly",
            "chat.memberships.readonly",
            "chat.messages.readonly",
            "chat.messages.create",
            "chat.users.readstate",
            "chat.users.spacesettings",
        ],
        // `get_notification_settings` has no read-only scope.
        read_scopes: &[
            "chat.spaces.readonly",
            "chat.memberships.readonly",
            "chat.messages.readonly",
            "chat.users.spacesettings",
        ],
    },
    Product {
        name: "tasks",
        manual: "google_tasks",
        hint: "Google Tasks: task lists and tasks",
        scopes: &["tasks"],
        read_scopes: &["tasks.readonly"],
    },
    Product {
        name: "people",
        manual: "google_people",
        hint: "Google contacts and your profile",
        scopes: &["contacts.readonly", "userinfo.profile"],
        read_scopes: &["contacts.readonly", "userinfo.profile"],
    },
];

/// Added by `--workspace`: the organization directory (`people.search_directory_people`), which personal accounts
/// don't have.
pub const WORKSPACE_SCOPES: &[&str] = &["directory.readonly"];

/// The product called `name`.
pub fn product(name: &str) -> Option<&'static Product> {
    PRODUCTS.iter().find(|p| p.name == name)
}

/// Tools that worked in a live test (2026-12-05 to 07, a personal Google account, on test items the run created). Any
/// other tool's description starts with `(untested)` and it gets the tag `untested`.
pub const TESTED: &[&str] = &[
    "google_calendar.create_event",
    "google_calendar.delete_event",
    "google_calendar.get_event",
    "google_calendar.list_calendars",
    "google_calendar.list_events",
    "google_calendar.respond_to_event",
    "google_calendar.search_events",
    "google_calendar.suggest_time",
    "google_calendar.update_event",
    "google_chat.get_notification_settings",
    "google_chat.list_memberships",
    "google_chat.list_messages",
    "google_chat.mark_as_read",
    "google_chat.mark_as_unread",
    "google_chat.search_conversations",
    "google_chat.search_messages",
    "google_chat.update_notification_settings",
    "google_docs.read_doc",
    "google_docs.update_doc",
    "google_drive.add_comment_reply",
    "google_drive.copy_file",
    "google_drive.create_file",
    "google_drive.download_file_content",
    "google_drive.get_file_metadata",
    "google_drive.get_file_permissions",
    "google_drive.list_file_revisions",
    "google_drive.list_recent_files",
    "google_drive.list_shared_drives",
    "google_drive.read_file_content",
    "google_drive.request_access",
    "google_drive.resolve_comment_thread",
    "google_drive.search_files",
    "google_drive.share_file",
    "google_drive.trash_file",
    "google_drive.update_file",
    "google_drive.upload_file_revision",
    "google_gmail.apply_sensitive_message_label",
    "google_gmail.apply_sensitive_thread_label",
    "google_gmail.create_draft",
    "google_gmail.create_filter",
    "google_gmail.create_label",
    "google_gmail.forward",
    "google_gmail.get_draft",
    "google_gmail.get_message",
    "google_gmail.get_thread",
    "google_gmail.label_message",
    "google_gmail.label_thread",
    "google_gmail.list_drafts",
    "google_gmail.list_filters",
    "google_gmail.list_labels",
    "google_gmail.mark_message_spam",
    "google_gmail.mark_thread_spam",
    "google_gmail.reply",
    "google_gmail.search_threads",
    "google_gmail.send_message",
    "google_gmail.trash_message",
    "google_gmail.trash_thread",
    "google_gmail.unlabel_message",
    "google_gmail.unlabel_thread",
    "google_gmail.unmark_message_spam",
    "google_gmail.unmark_thread_spam",
    "google_gmail.untrash_message",
    "google_gmail.untrash_thread",
    "google_gmail.update_draft",
    "google_gmail.update_label",
    "google_gmail.update_message_labels",
    "google_people.get_user_profile",
    "google_people.search_contacts",
    "google_sheets.append_values",
    "google_sheets.batch_clear_values",
    "google_sheets.copy_sheet_to_another_spreadsheet",
    "google_sheets.get_spreadsheet",
    "google_sheets.get_values",
    "google_sheets.insert_dimension",
    "google_sheets.update_formulas",
    "google_sheets.update_spreadsheet",
    "google_sheets.update_values",
    "google_slides.read_presentation",
    "google_slides.read_slide_page",
    "google_slides.read_slide_page_thumbnail",
    "google_slides.update_presentation",
    "google_tasks.complete_task",
    "google_tasks.create_task",
    "google_tasks.delete_task",
    "google_tasks.get_task",
    "google_tasks.list_task_lists",
    "google_tasks.list_tasks",
    "google_tasks.uncomplete_task",
    "google_tasks.undelete_task",
    "google_tasks.update_task",
];

/// A first sentence in the words people use, put before Google's description where Google's own words miss them
/// (found with `search-test`). Only what the tool does, never wording to game the ranking.
pub const SUMMARIES: &[(&str, &str)] = &[
    (
        "google_calendar.create_event",
        "Schedules a meeting or appointment: an event with a start and end time, optionally with guests, who get an \
         invitation.",
    ),
    (
        "google_calendar.respond_to_event",
        "Accepts, declines or tentatively accepts a meeting invitation (RSVP).",
    ),
    (
        "google_drive.get_file_permissions",
        "Shows who has access to a file and with which role (its sharing).",
    ),
    ("google_sheets.update_values", "Writes values into the cells of a range."),
    (
        "google_people.search_contacts",
        "Finds a contact (a person in your Google contacts) by name, email address or phone number.",
    ),
    // Google's "create or upload a File" hides that this is how a new Doc, Sheet, Slides deck or folder is made
    // (google_docs has no create tool).
    (
        "google_drive.create_file",
        "Creates a new Google Doc, Sheet, Slides presentation or folder in Drive, or uploads a file.",
    ),
    (
        "google_drive.search_files",
        "Finds files in Google Drive (documents, spreadsheets, presentations, PDFs, folders) by name, content, \
         owner, date or sharing.",
    ),
    (
        "google_gmail.search_threads",
        "Finds emails in Gmail: from a sender, about a subject, unread, or within dates.",
    ),
];

/// What the live tests found that the tools' own descriptions don't say, appended to those descriptions.
pub const NOTES: &[(&str, &str)] = &[
    (
        "google_calendar.list_events",
        "Refuses the whole request (\"restricted by DLP or grounding policies\") when the time range holds an event \
         another account created, even on your own calendar, and never asks for approval. Narrow the time range, or \
         use search_events and get_event (which asks).",
    ),
    (
        "google_calendar.list_calendars",
        "Refuses a page that holds a calendar shared by or subscribed from someone else; pageSize 1 lists the others \
         one by one. The first calendar listed is not necessarily the user's own: use the calendar id \"primary\".",
    ),
    (
        "google_calendar.respond_to_event",
        "Works only on an event another account invited you to; on an event you organize it answers that you are not \
         an attendee.",
    ),
    (
        "google_gmail.create_label",
        "The new label's id is in labelId of the answer.",
    ),
    (
        "google_gmail.create_filter",
        "Needs the gmail.settings.basic scope (in google-manuals' sign-in profile). No tool deletes a filter or a \
         label: remove them in Gmail.",
    ),
    (
        "google_chat.send_message",
        "On a personal Google account Google refused it, even in a space with only that account in it: \"This tool \
         cannot send messages in external spaces.\" (2026-12-07). The other Chat tools work there.",
    ),
    (
        "google_drive.add_comment_reply",
        "No tool creates a comment, and docs.read_doc doesn't list them: comment ids come from \
         read_file_content with includeComments.",
    ),
    (
        "google_drive.resolve_comment_thread",
        "Comment ids come from read_file_content with includeComments.",
    ),
    (
        "google_drive.request_access",
        "Only for a file another account owns; Google emails the owner.",
    ),
    (
        "google_drive.create_file",
        "Takes inline textContent or base64Content in one MCP call; for large binary files (above ~20 MiB), use \
         google_drive.upload_file_content (streams from disk via Drive REST uploadType=media), then update_file for \
         title/parentId.",
    ),
    (
        "google_drive.upload_file_revision",
        "Blob files only (refuses Google Docs/Sheets/Slides). Updating existing files not created by this OAuth \
         client needs the full drive scope (not drive.file). Takes inline textContent or base64Content in one MCP \
         call; for large binary files (above ~20 MiB), use google_drive.upload_file_revision_media (streams from \
         disk via Drive REST uploadType=media and preserves the file id).",
    ),
    (
        "google_drive.get_shared_drive_metadata",
        "Shared drives exist only in Google Workspace accounts.",
    ),
    (
        "google_people.search_directory_people",
        "Google Workspace accounts only, with the directory.readonly scope (google-manuals generate --workspace).",
    ),
];
