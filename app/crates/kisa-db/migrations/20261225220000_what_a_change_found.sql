-- What else there was before the server was first asked for a change: how the mailboxes were numbered,
-- and which of its messages had the label it is about. NULL until then, and in rows of an older app.
ALTER TABLE `mail_changes` ADD `found` text;
