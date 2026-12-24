import { CircleCheckIcon } from "lucide-react";
import { useEffect, useState } from "react";

import { Plain, type Send } from "./parts";
import type { Notice } from "./state";

/** How long an email waits, and any other notice stays. The app has the same. */
const SENDING_SECONDS = 10;
const LIFE_MS = 8000;

const button =
  "inline-flex h-6 shrink-0 items-center rounded-lg bg-primary px-2 text-xs font-medium text-primary-foreground transition-colors hover:bg-primary/85";

/** Drawn anew for each notice: its key is the notice's id. */
export const Toast = ({ notice, send }: { notice: Notice; send: Send }) => {
  const [seconds, setSeconds] = useState(SENDING_SECONDS);
  const { detail, id, isSending, link, text, undo } = notice;

  useEffect(() => {
    if (!isSending) {
      const timer = window.setTimeout(() => send({ id, type: "expire" }), LIFE_MS);
      return () => window.clearTimeout(timer);
    }
    if (seconds === 0) {
      send({ id, type: "expire" });
      return;
    }
    const timer = window.setTimeout(() => setSeconds(seconds - 1), 1000);
    return () => window.clearTimeout(timer);
  }, [id, isSending, seconds, send]);

  return (
    <div className="demo-toast flex w-89 max-w-full items-center gap-3 rounded-xl border bg-card px-4 py-3.5 shadow-lg">
      {isSending ? (
        <span
          aria-hidden="true"
          className="w-7 shrink-0 text-center font-mono text-xl font-medium tabular-nums"
        >
          {seconds}
        </span>
      ) : (
        <CircleCheckIcon aria-hidden="true" className="size-4 shrink-0" />
      )}
      <div className="flex min-w-0 flex-1 flex-col gap-0.5">
        {isSending ? (
          <>
            <span className="truncate text-[0.625rem] font-semibold uppercase tracking-wide text-muted-foreground">
              {text}
            </span>
            <span className="truncate text-[13px] font-medium">{detail}</span>
          </>
        ) : (
          <>
            <span className="text-[13px] font-medium">{text}</span>
            {detail ? <span className="text-xs text-muted-foreground">{detail}</span> : null}
          </>
        )}
      </div>
      {undo ? (
        <Plain className={button} onClick={() => send({ type: "undo" })} title="Undo (Z)">
          Undo
        </Plain>
      ) : null}
      {link ? (
        <a className={button} href={link.href}>
          {link.label}
        </a>
      ) : null}
    </div>
  );
};
