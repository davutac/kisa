-- A message the user sends goes out as scheduled mail does. `is_on_its_way` keeps it out of the list
-- while the window that sent it waits for the answer. A reply's conversation is kept in
-- `reply_thread_id` until it is sent, so that the conversation can take the next draft meanwhile.
ALTER TABLE `scheduled_messages` ADD `is_on_its_way` integer DEFAULT false NOT NULL;--> statement-breakpoint
ALTER TABLE `scheduled_messages` ADD `reply_thread_id` text;
