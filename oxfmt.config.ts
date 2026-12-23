import { defineConfig } from "oxfmt";
import ultracite from "ultracite/oxfmt";

export default defineConfig({
  ...ultracite,
  ignorePatterns: [
    ...(ultracite.ignorePatterns ?? []),
    "apps/marketing/src/components/ui/**",
    "apps/rune/**",
  ],
  sortTailwindcss: {
    functions: ["cn", "clsx"],
    preserveDuplicates: false,
    preserveWhitespace: false,
  },
});
