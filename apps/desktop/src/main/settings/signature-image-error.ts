import { Schema } from "effect";

// oxlint-disable-next-line unicorn/throw-new-error
export class SignatureImageError extends Schema.TaggedError<
  SignatureImageError,
  { readonly brand: unique symbol }
>()("SignatureImageError", { message: Schema.String }) {}
