-- The styles AI writes in. The first four are ordinary rows, written here so that they come once and
-- one the user deletes stays deleted. `is_generic` marks one that nobody has changed yet, which may
-- still be rewritten from the user's sent mail.
CREATE TABLE `writing_styles` (
	`id` text PRIMARY KEY NOT NULL,
	`name` text NOT NULL,
	`instructions` text NOT NULL,
	`is_generic` integer DEFAULT false NOT NULL,
	`position` integer NOT NULL,
	`updated_at` integer NOT NULL
);
--> statement-breakpoint
-- Passages from sent mail that show a style. They are mail, so they go with their account.
CREATE TABLE `writing_style_examples` (
	`id` integer PRIMARY KEY AUTOINCREMENT NOT NULL,
	`style_id` text NOT NULL,
	`account_id` text NOT NULL,
	`text` text NOT NULL,
	CONSTRAINT `fk_writing_style_examples_style_id` FOREIGN KEY (`style_id`) REFERENCES `writing_styles`(`id`) ON DELETE CASCADE,
	CONSTRAINT `fk_writing_style_examples_account_id` FOREIGN KEY (`account_id`) REFERENCES `mail_accounts`(`account_id`) ON DELETE CASCADE
);
--> statement-breakpoint
CREATE INDEX `writing_style_examples_style_idx` ON `writing_style_examples` (`style_id`,`id`);
--> statement-breakpoint
CREATE INDEX `writing_style_examples_account_idx` ON `writing_style_examples` (`account_id`);
--> statement-breakpoint
INSERT INTO `writing_styles` (`id`, `name`, `instructions`, `is_generic`, `position`, `updated_at`) VALUES
	('professional', 'Professional', 'Polite and businesslike, without stiff or old-fashioned phrases.', true, 1, 0),
	('friendly', 'Friendly', 'Warm and personal, but still suitable for someone I work with.', true, 2, 0),
	('casual', 'Casual', 'Relaxed and informal, as to someone I know well.', true, 3, 0),
	('direct', 'Direct', 'Short and to the point, with the main point first and no small talk, but never rude.', true, 4, 0);
