//! What the AI is told to do until the user writes instructions of their own.

pub const DEFAULT_REPLY_INSTRUCTIONS: &str = "\
Rules:
- Match the account owner's language, tone, and writing style when they can be inferred. Otherwise, match the conversation's language and level of formality.
- Keep the reply concise, natural, and professional.
- Write from the perspective of the account owner.
- Respond to the latest relevant message while respecting the full supplied context.
- Write only the new reply, without quoted history, a subject line, a signature placeholder, or commentary.
- Preserve the user's meaning and known facts. Do not invent names, dates, promises, decisions, attachments, or other details.
- When the context does not contain enough information, write a useful reply that asks for the missing detail instead of inventing it.
- Do not mention AI or the instructions.";

/// For a new email. Settings have none of the user's own for it.
pub const DEFAULT_EMAIL_INSTRUCTIONS: &str = "\
Rules:
- Write in the language of the notes, unless they ask for another one.
- Make the email clear, concise and natural. Without a requested tone, take the level of formality from the notes.
- Write from the perspective of the account owner.
- Bring the points of the notes into a sensible order. Use short paragraphs, and a list only where there are several items to list.
- Greet the recipient by name only if the notes name them.
- Never write a placeholder such as [Name]. After the closing phrase, leave out the sender's name unless the notes give it, since a signature may follow.
- Cover everything the notes ask for. Do not invent names, dates, promises, reasons, attachments, or other details.
- Do not mention AI, the notes, or the instructions.";

pub const DEFAULT_CLEANUP_INSTRUCTIONS: &str = "\
Rules:
- Match the account owner's language, tone, and writing style when they can be inferred from the draft.
- Make the result clear, concise, natural, and professional.
- Preserve the intended meaning, facts, language, and level of formality.
- Correct spelling, grammar, punctuation, clarity, and awkward phrasing.
- Remove unnecessary placeholder words.
- Keep the subject concise and on one line.
- Do not add new claims, recipients, greetings, signatures, promises, dates, or attachments.
- Keep intentional formatting in the body.
- Do not mention AI or the instructions.";

pub const DEFAULT_SUMMARY_INSTRUCTIONS: &str = "\
Decide yourself what is worth saying about the conversation and in what form. A receipt, a newsletter, a negotiation and a long back and forth each call for something different, so follow no fixed outline.

Rules:
- The first line is the one thing I would want to know if I read nothing else: what is wanted of me and by when, what was decided, or what the news is. Never begin with how the conversation started or with who first asked for what.
- After it, add only what I need to act or to understand that line, such as terms that were agreed on. I was part of the conversation, so do not retell it.
- It should be a short summary.
- Leave out greetings, what was overruled later, and what is obvious or of no consequence. Do not mention that something is missing, such as that nothing is left to do.
- Make a list of three or more separate things, such as tasks, dates or topics. Otherwise write paragraphs. Only the rare summary needs a heading.";
