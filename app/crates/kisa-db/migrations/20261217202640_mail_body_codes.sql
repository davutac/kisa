CREATE TABLE `mail_body_codes` (
	`account_id` text NOT NULL,
	`message_id` text NOT NULL,
	`offset` integer NOT NULL,
	CONSTRAINT `mail_body_codes_pk` PRIMARY KEY(`account_id`, `message_id`),
	CONSTRAINT `fk_mail_body_codes_account_id_message_id_mail_messages_account_id_message_id_fk` FOREIGN KEY (`account_id`,`message_id`) REFERENCES `mail_messages`(`account_id`,`message_id`) ON DELETE CASCADE
);
