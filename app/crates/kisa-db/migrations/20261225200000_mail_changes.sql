-- What the user did to their mail and the server does not have yet, in the order they did it. The
-- messages are named besides the conversations, because mail that comes later was not acted on.
-- `attempts` counts how often the server was asked. `copies` says where the messages were before the
-- first time, which tells how far an attempt got whose answer was lost. `undoes` is the change an Undo
-- takes back. `is_quiet` is set on what Kisa did by itself, whose failure needs no word. A change stays
-- for a while once it is done, with `done_at`, so that its Undo knows what it acted on.
CREATE TABLE `mail_changes` (
	`id` integer PRIMARY KEY AUTOINCREMENT NOT NULL,
	`account_id` text NOT NULL,
	`action` text NOT NULL,
	`thread_ids` text NOT NULL,
	`message_ids` text NOT NULL,
	`copies` text NOT NULL,
	`attempts` integer DEFAULT 0 NOT NULL,
	`undoes` integer,
	`is_quiet` integer DEFAULT false NOT NULL,
	`created_at` integer NOT NULL,
	`done_at` integer,
	CONSTRAINT `fk_mail_changes_account_id` FOREIGN KEY (`account_id`) REFERENCES `mail_accounts`(`account_id`) ON DELETE CASCADE
);
--> statement-breakpoint
CREATE INDEX `mail_changes_account_idx` ON `mail_changes` (`account_id`,`id`);
