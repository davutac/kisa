# Composer templates

Templates are local to the encrypted database. Use **Templates** to create, edit, save
or delete one. A template needs a name. Its account, recipients, subject and body are optional.

## Applying a template

In a new message, type `/` at the start of a paragraph or after whitespace and filter by
name. Choose a result with Enter, Tab or a click. Escape dismisses the menu.

**Applying a template replaces To, Cc, Bcc, Subject and Body, including empty fields.**
The body starts a new undo history. Attachments stay in place. A template with an account
selects that sender unless the message already has a fixed scheduled sender. A template
without an account keeps the selected sender. Disconnecting an account clears its reference
on templates so they remain usable.

## Variables

Use **Insert variable** in the subject or body. The [composer](../../app/crates/kisa-ui/src/templates/slash.rs)
resolves both fields at application time. The result is editable text.

| Expression | Value |
| --- | --- |
| `{{date}}`, `{{time}}`, `{{datetime}}` | Local date, time or both |
| `{{date:dd.MM.yyyy}}`, `{{time:HH:mm}}` | Custom formats. `MM` means month and `mm` means minute |
| `{{account.email}}`, `{{account.name}}` | Account address and optional display name |
| `{{to.email}}` | The single To address, empty for zero or multiple recipients |

The [shared template module](../../app/crates/kisa-shared/src/template) defines the picker
choices, parsing and validation. Unknown variables and unsupported formats are errors.
The name and recipient fields do not expand variables.
