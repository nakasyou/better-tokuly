import {
  type AnyFieldLikeMetaBase,
  type AnyFieldMeta,
  createFormHook,
  createFormHookContexts,
  defaultValidationLogic,
  useStore,
  type ValidationLogicFn,
} from "@tanstack/react-form";
import { errorReason } from "@tokuly/api";
import type { FormEvent, ReactNode } from "react";
import * as v from "valibot";
import { errorMessage, reasonText } from "#/lib/errors";
import { Button, type ButtonProps } from "./button";
import { TextArea, type TextAreaProps, TextField, type TextFieldProps } from "./field";

/**
 * Forms on TanStack Form. A form gets its fields' rules as valibot schemas
 * (`@tokuly/core/<feature>/rules`, or a proto's rules through
 * `@tokuly/api`), whose messages are API reasons (`HANDLE_TAKEN`): a field
 * shows the same `errors` text for a value the form refuses itself as for
 * one the server refuses (`refuseFields`).
 *
 * Each field carries its own rule (`validators={{ onChange: rule }}`), not
 * the form one schema of all: TanStack Form submits only once every field
 * passes, and runs a form-level schema after that, so its errors would stay
 * unsaid while a field (a taken handle) is refused.
 *
 *   const form = useAppForm({ defaultValues, onSubmit });
 *   <form.AppForm>
 *     <form.Form>
 *       <form.AppField name="displayName" validators={{ onChange: displayNameRule }}>
 *         {(field) => <field.TextField label="なまえ" />}
 *       </form.AppField>
 *       <form.SubmitButton>保存する</form.SubmitButton>
 *     </form.Form>
 *   </form.AppForm>
 *
 * An error shows once the field has been left or a submit was tried, so a
 * half-typed address is not called wrong; `live` shows it while typing, for a
 * field whose every character counts (a handle).
 */

const { fieldContext, formContext, useFieldContext, useFormContext } = createFormHookContexts();

/** The i18n namespace a form's reasons are looked up in first (`errors.<REASON>` there). */
type Namespaced = { namespace?: string };

/** The text of a field error: a reason from a schema or the server, or a text as it is. */
function errorTextOf(error: unknown, namespace: string | undefined): string | undefined {
  const message =
    typeof error === "string"
      ? error
      : typeof error === "object" && error !== null && "message" in error
        ? String(error.message)
        : undefined;
  if (!message) return undefined;
  return reasonText(message, { namespace }) ?? message;
}

/** The first error of the field in context, once it is time to show it (see above). */
function useFieldError(live: boolean, namespace: string | undefined): string | undefined {
  const field = useFieldContext<unknown>();
  const tried = useStore(field.form.store, (state) => state.submissionAttempts > 0);
  // Subscribed, not read off `field.state`: a render must follow every change of the field.
  const meta: AnyFieldMeta = useStore(field.store, (state) => state.meta);
  // A refusal of the server or an async check is news whenever it comes.
  const shown = live || tried || meta.isBlurred || meta.errorMap.onServer !== undefined;
  if (!shown) return undefined;
  for (const error of meta.errors.flat()) {
    const text = errorTextOf(error, namespace);
    if (text) return text;
  }
  return undefined;
}

type ControlledProps = "value" | "onChange" | "onBlur" | "name" | "error";

function FormTextField({
  live = false,
  namespace,
  input,
  ...props
}: Omit<TextFieldProps, ControlledProps> &
  Namespaced & {
    live?: boolean;
    /** What the field keeps of what is typed (`handleInput`). */
    input?: (text: string) => string;
  }) {
  const field = useFieldContext<string>();
  const value = useStore(field.store, (state) => state.value);
  const error = useFieldError(live, namespace);
  return (
    <TextField
      {...props}
      name={field.name}
      value={value}
      onChange={(event) =>
        field.handleChange(input ? input(event.target.value) : event.target.value)
      }
      onBlur={field.handleBlur}
      error={error}
    />
  );
}

function FormTextArea({
  live = false,
  namespace,
  ...props
}: Omit<TextAreaProps, ControlledProps> & Namespaced & { live?: boolean }) {
  const field = useFieldContext<string>();
  const value = useStore(field.store, (state) => state.value);
  const error = useFieldError(live, namespace);
  return (
    <TextArea
      {...props}
      name={field.name}
      value={value}
      onChange={(event) => field.handleChange(event.target.value)}
      onBlur={field.handleBlur}
      error={error}
    />
  );
}

/** A check box whose label is `children`; its error shows under it. */
function FormCheckbox({ children, namespace }: Namespaced & { children: ReactNode }) {
  const field = useFieldContext<boolean>();
  const checked = useStore(field.store, (state) => state.value);
  const error = useFieldError(false, namespace);
  return (
    <div className="flex flex-col gap-1.5">
      <label className="flex items-start gap-3 rounded-2xl bg-surface-2 p-3 text-sm font-normal">
        <input
          type="checkbox"
          name={field.name}
          checked={checked}
          onChange={(event) => field.handleChange(event.target.checked)}
          onBlur={field.handleBlur}
          aria-invalid={error ? true : undefined}
          className="mt-0.5 size-5 accent-[var(--brand)]"
        />
        <span>{children}</span>
      </label>
      {error && (
        <p role="alert" className="px-1 text-sm font-normal text-danger">
          {error}
        </p>
      )}
    </div>
  );
}

/**
 * Any other control bound to the field in context (a switch, a picker):
 * `children` gets the value and the setter, and is drawn again whenever the
 * field changes.
 */
function FormControl<Value>({
  children,
}: {
  children: (value: Value, change: (value: Value) => void) => ReactNode;
}) {
  const field = useFieldContext<Value>();
  const value = useStore(field.store, (state) => state.value);
  return children(value, field.handleChange);
}

/**
 * The error of a field drawn by the feature itself (a list of check boxes),
 * for under it.
 */
function FormErrors({ namespace }: Namespaced) {
  const error = useFieldError(false, namespace);
  if (!error) return null;
  return (
    <p role="alert" className="mt-1.5 px-1 text-sm font-normal text-danger">
      {error}
    </p>
  );
}

/** Resolves once no check of the form is running. */
function settled(store: {
  state: { isValidating: boolean };
  subscribe(next: () => void): { unsubscribe(): void };
}): Promise<void> {
  if (!store.state.isValidating) return Promise.resolve();
  return new Promise((resolve) => {
    const watch = store.subscribe(() => {
      if (store.state.isValidating) return;
      watch.unsubscribe();
      resolve();
    });
  });
}

/**
 * The `<form>` element: submitting runs the rules and then `onSubmit`. The
 * browser's own checks are off (`noValidate`): the rules say what is wrong,
 * in the app's words. `id` lets a submit button outside it (a dialog's
 * footer, `form={id}`) send it.
 */
function Form({
  id,
  className,
  children,
}: {
  id?: string;
  className?: string;
  children: ReactNode;
}) {
  const form = useFormContext();
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    event.stopPropagation();
    // A check still running (a handle asked about a moment ago) would make TanStack Form drop
    // this submit without a word: it is sent once the check has answered.
    await settled(form.store);
    // TanStack Form leaves the untouched fields unchecked when a touched one is already
    // wrong; one press should say everything that is wrong, so those are checked too.
    const blocked = !form.state.canSubmit;
    await form.handleSubmit();
    if (!blocked) return;
    await form.validateAllFields("submit");
    // Blocked by nothing that is still wrong (a check that has since answered): send it now.
    if (form.state.isValid) await form.handleSubmit();
  };
  return (
    <form id={id} onSubmit={(event) => void submit(event)} noValidate className={className}>
      {children}
    </form>
  );
}

/**
 * The submit button: busy while submitting, off while a check runs, and
 * after a submit was tried, while a rule is still broken. Before that it
 * stays on: pressing it shows what is wrong (an error waits for its field to
 * be left), where a button turned off would not say why.
 */
function SubmitButton({ disabled, ...props }: Omit<ButtonProps, "type" | "loading">) {
  const form = useFormContext();
  const [submitting, blocked, validating] = useStore(form.store, (state) => [
    state.isSubmitting,
    state.submissionAttempts > 0 && !state.canSubmit,
    state.isValidating,
  ]);
  return (
    <Button
      {...props}
      type="submit"
      loading={submitting}
      disabled={disabled || blocked || validating}
    />
  );
}

/** A form-level error (not of one field): `errors.<REASON>` or the error's message. */
function FormError({ error }: { error: string | null | undefined }) {
  if (!error) return null;
  return (
    <p role="alert" className="rounded-2xl bg-danger/10 px-4 py-3 text-sm font-bold text-danger">
      {error}
    </p>
  );
}

const hook = createFormHook({
  fieldContext,
  formContext,
  fieldComponents: {
    TextField: FormTextField,
    TextArea: FormTextArea,
    Checkbox: FormCheckbox,
    Errors: FormErrors,
    Control: FormControl,
  },
  formComponents: { Form, SubmitButton },
});

/**
 * form-core's own order of checks, except that leaving a field keeps a
 * server's refusal (`refuseFields`, its `onServer` error): form-core 1.33.5
 * clears it on a blur as on a change, so the refusal would go before
 * anything was fixed.
 */
export const refusalsStay: ValidationLogicFn = (props) =>
  defaultValidationLogic({
    ...props,
    runValidation: (run) =>
      props.runValidation(
        props.event.type === "blur"
          ? { ...run, validators: run.validators.filter((each) => each?.cause !== "server") }
          : run,
      ),
  });

export const useAppForm: typeof hook.useAppForm = (options) =>
  hook.useAppForm({ validationLogic: refusalsStay, ...options });
export const { withForm } = hook;

export { FormError, FormTextField, useFieldContext };

/**
 * The reason a rule refuses `value` with, for a validator that picks its
 * rule from another field (`onChangeListenTo`).
 */
export function reasonOf(rule: v.GenericSchema, value: unknown): string | undefined {
  return v.safeParse(rule, value).issues?.[0]?.message;
}

/** A form whose fields can be marked refused (`refuseFields`). */
interface RefusableForm<Name extends string> {
  setFieldMeta(name: Name, update: (meta: AnyFieldLikeMetaBase) => AnyFieldLikeMetaBase): void;
  getFieldInfo(name: Name): { instance: unknown };
}

/**
 * Puts a refusal of the server under the field it is about (`fieldOf`
 * reason → field), where it stays until that field's value changes (or the
 * form is sent again, which asks the server anew). Returns the text to show
 * for the whole form instead when no field takes the reason, or the field
 * is not on screen (folded away: form-core keeps no errors of a field that
 * is not mounted, so the refusal would show nowhere).
 *
 * It is the field's `onServer` error, which form-core clears on a change and
 * a submit of a field with a rule (`fieldOf` names only such fields);
 * `refusalsStay` keeps it on a blur. (An `onSubmit` one would go on a blur
 * too.)
 */
export function refuseFields<Name extends string>(
  form: RefusableForm<Name>,
  error: unknown,
  fieldOf: Partial<Record<string, Name>>,
  namespace?: string,
): string | undefined {
  const reason = errorReason(error);
  const field = reason ? fieldOf[reason] : undefined;
  if (!field || !reason || !form.getFieldInfo(field).instance)
    return errorMessage(error, { namespace });
  form.setFieldMeta(field, (meta) => ({
    ...meta,
    errorMap: { ...meta.errorMap, onServer: reason },
  }));
  return undefined;
}
