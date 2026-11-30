import { type InputHTMLAttributes, type ReactNode, useId } from "react";

const SHAPE = "h-11 rounded-control border-2 bg-surface px-3 font-medium";
const CONTROL = `${SHAPE} border-line focus:border-brand`;
/** A control whose value is refused: the border says so even while it has focus. */
const REFUSED = `${SHAPE} border-danger focus:border-danger`;

/**
 * A labelled text or number input, with an optional hint, or what is wrong
 * with it, below. Both are tied to the input by `aria-describedby`, so they
 * are read after its name rather than as part of it.
 */
export function TextInput({
  label,
  hint,
  error,
  ...input
}: { label: string; hint?: string; error?: string } & InputHTMLAttributes<HTMLInputElement>) {
  const id = useId();
  const note = error ?? hint;
  return (
    <div className="flex flex-col gap-1.5 text-sm font-bold">
      <label htmlFor={id}>{label}</label>
      <input
        id={id}
        className={error ? REFUSED : CONTROL}
        aria-invalid={error ? true : undefined}
        aria-describedby={note ? `${id}-note` : undefined}
        {...input}
      />
      {note && (
        <span
          id={`${id}-note`}
          className={error ? "text-xs font-bold text-danger" : "text-xs font-medium text-ink-soft"}
          role={error ? "alert" : undefined}
        >
          {note}
        </span>
      )}
    </div>
  );
}

/** A labelled choice among a few options. */
export function SelectInput({
  label,
  value,
  options,
  onChange,
  disabled,
}: {
  label: string;
  value: string;
  options: { value: string; label: string }[];
  onChange(value: string): void;
  disabled?: boolean;
}) {
  return (
    <label className="flex flex-col gap-1.5 text-sm font-bold">
      {label}
      <select
        className={`${CONTROL} disabled:opacity-50`}
        value={value}
        disabled={disabled}
        onChange={(event) => onChange(event.target.value)}
      >
        {options.map((option) => (
          <option key={option.value} value={option.value}>
            {option.label}
          </option>
        ))}
      </select>
    </label>
  );
}

/** A switch on a line of its own: its label on the left, an optional hint below. */
export function CheckRow({
  label,
  hint,
  checked,
  onChange,
}: {
  label: string;
  hint?: string;
  checked: boolean;
  onChange(checked: boolean): void;
}) {
  return (
    <label className="flex items-center gap-3 rounded-xl px-1 py-2 text-sm font-bold">
      <input
        type="checkbox"
        className="size-4 accent-[var(--brand)]"
        checked={checked}
        onChange={(event) => onChange(event.target.checked)}
      />
      <span className="flex flex-col">
        {label}
        {hint && <span className="text-xs font-medium text-ink-soft">{hint}</span>}
      </span>
    </label>
  );
}

/** Two fields side by side where there is room. */
export function Pair({ children }: { children: ReactNode }) {
  return <div className="grid gap-3 sm:grid-cols-2">{children}</div>;
}
