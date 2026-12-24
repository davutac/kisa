import { useEffect, useRef } from "react";

import { cn } from "@/lib/utils";

import { accounts } from "./mail";
import { Plain, ProviderIcon, type Send } from "./parts";
import type { Letter } from "./state";

export const LetterForm = ({ letter, send }: { letter: Letter; send: Send }) => {
  const to = useRef<HTMLInputElement>(null);
  useEffect(() => to.current?.focus({ preventScroll: true }), []);

  const field = (name: "body" | "subject" | "to") => ({
    onChange: ({ target }: { target: { value: string } }) =>
      send({ letter: { [name]: target.value }, type: "letter" }),
    value: letter[name],
  });

  return (
    <div className="flex h-full flex-col px-4 pb-4 pt-1">
      <div className="flex min-h-0 flex-1 flex-col divide-y rounded-2xl border bg-card">
        <div className="flex h-10 shrink-0 items-center gap-1.5 px-4">
          <span className="w-10 text-xs font-medium text-muted-foreground">From</span>
          {accounts.map(({ email }) => (
            <Plain
              aria-label={`Send from ${email}`}
              aria-pressed={email === letter.from}
              className={cn(
                "flex h-7 items-center gap-1.5 rounded-full px-1.5 text-xs font-medium transition-colors",
                email === letter.from
                  ? "bg-secondary pe-2.5"
                  : "text-muted-foreground opacity-60 hover:opacity-100"
              )}
              key={email}
              onClick={() => send({ letter: { from: email }, type: "letter" })}
              title={email}
            >
              <ProviderIcon account={email} />
              {email === letter.from ? email : null}
            </Plain>
          ))}
        </div>
        <label className="flex h-10 shrink-0 items-center px-4">
          <span className="w-10 text-xs font-medium text-muted-foreground">To</span>
          <input
            {...field("to")}
            autoComplete="off"
            className="min-w-0 flex-1 bg-transparent text-sm outline-none placeholder:text-muted-foreground"
            data-1p-ignore
            placeholder="maya@example.com"
            ref={to}
            spellCheck={false}
          />
        </label>
        <div className="flex min-h-0 flex-1 flex-col px-4 pt-5">
          <input
            {...field("subject")}
            aria-label="Subject"
            autoComplete="off"
            className="bg-transparent text-lg font-semibold tracking-tight outline-none placeholder:text-muted-foreground/70"
            placeholder="Subject"
          />
          <textarea
            {...field("body")}
            aria-label="Message"
            className="mt-2 min-h-0 flex-1 resize-none bg-transparent pb-4 text-sm leading-relaxed outline-none placeholder:text-muted-foreground"
            placeholder="Write your message"
          />
        </div>
      </div>
    </div>
  );
};
