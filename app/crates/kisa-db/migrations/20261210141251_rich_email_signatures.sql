CREATE TABLE `signature_images` (
	`account_email` text NOT NULL,
	`content_id` text NOT NULL,
	`created_at` integer NOT NULL,
	`filename` text NOT NULL,
	`height` integer NOT NULL,
	`id` text PRIMARY KEY,
	`media_type` text NOT NULL,
	`rendered_data` blob NOT NULL,
	`size` integer NOT NULL,
	`source_data` blob NOT NULL,
	`width` integer NOT NULL
);
--> statement-breakpoint
ALTER TABLE `mail_drafts` ADD `signature_removed` integer DEFAULT false NOT NULL;--> statement-breakpoint
ALTER TABLE `mail_drafts` ADD `signature_snapshot` text;--> statement-breakpoint
CREATE INDEX `signature_images_account_idx` ON `signature_images` (`account_email`);--> statement-breakpoint
ALTER TABLE `mail_drafts` DROP COLUMN `signature_account_email`;--> statement-breakpoint
ALTER TABLE `mail_drafts` DROP COLUMN `signature_html`;--> statement-breakpoint
ALTER TABLE `mail_drafts` DROP COLUMN `signature_text`;