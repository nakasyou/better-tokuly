import { useStore } from "@tanstack/react-form";
import { handleInput, handleRefusal, handleRule } from "@tokuly/core/profile/rules";
import { Check, X } from "lucide-react";
import { useState } from "react";
import * as v from "valibot";
import { FormTextField, useFieldContext } from "#/components/ui/form";
import { Spinner } from "#/components/ui/spinner";
import { authClient } from "#/lib/api";

/**
 * Asks whether a handle is free: the reason it is not (`HANDLE_TAKEN`), or
 * undefined when it is. A person's (and a bot's) by default.
 */
export type HandleCheck = (handle: string, signal: AbortSignal) => Promise<string | undefined>;

const accountHandle: HandleCheck = async (handle, signal) => {
  const result = await authClient().checkHandle({ handle }, { signal });
  return result.available ? undefined : handleRefusal(result.reason);
};

/**
 * The validators of a handle field: the rule as typed, and a moment after
 * typing stops, whether the handle is free (`check`). `current` is the
 * handle already held, which needs no asking. `available` is the last handle
 * the server said is free, for `HandleField` to say so.
 */
export function useHandleValidators(current?: string, check: HandleCheck = accountHandle) {
  const [available, setAvailable] = useState<string>();
  const validators = {
    onChange: handleRule,
    onChangeAsyncDebounceMs: 350,
    onChangeAsync: async ({ value, signal }: { value: string; signal: AbortSignal }) => {
      if (value === current || !v.is(handleRule, value)) return undefined;
      try {
        const refused = await check(value, signal);
        if (refused) return refused;
        setAvailable(value);
      } catch {
        // Not knowing is no reason to block: saving checks again.
      }
      return undefined;
    },
  };
  return { validators, available };
}

/** A handle field: lower-cased as typed, with the check's answer next to it. */
export function HandleField({
  label,
  hint,
  availableHint,
  available,
  autoComplete,
  placeholder,
  namespace,
}: {
  label: string;
  hint: string;
  /** Said under the field instead of `hint` when the handle is free. */
  availableHint: string;
  /** From `useHandleValidators`. */
  available: string | undefined;
  /** `username` on sign-up; `off` where the account already has one. */
  autoComplete: string;
  placeholder?: string;
  /** The i18n namespace its reasons are looked up in first. */
  namespace?: string;
}) {
  const field = useFieldContext<string>();
  const { isValidating, isTouched, errors } = useStore(field.store, (state) => state.meta);
  const value = useStore(field.store, (state) => state.value);
  const refused = errors.length > 0;
  const free = !isValidating && !refused && value === available;
  return (
    <FormTextField
      live
      namespace={namespace}
      placeholder={placeholder}
      input={handleInput}
      label={label}
      hint={free ? <span className="font-bold text-success">{availableHint}</span> : hint}
      autoComplete={autoComplete}
      autoCapitalize="none"
      spellCheck={false}
      maxLength={24}
      trailing={
        isValidating ? (
          <Spinner className="mr-2 size-5 text-ink-faint" />
        ) : free ? (
          <Check className="mr-2 size-5 text-success" aria-hidden />
        ) : refused && isTouched ? (
          <X className="mr-2 size-5 text-danger" aria-hidden />
        ) : null
      }
    />
  );
}
