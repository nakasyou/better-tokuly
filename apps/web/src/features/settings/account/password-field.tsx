import { Eye, EyeOff } from "lucide-react";
import { type ComponentProps, useState } from "react";
import { TextField, type TextFieldProps } from "#/components/ui/field";
import { FormTextField } from "#/components/ui/form";
import { useTranslation } from "#/lib/use-translation";

/** The show / hide button inside a password field. */
function VisibilityToggle({ visible, onToggle }: { visible: boolean; onToggle(): void }) {
  const { t } = useTranslation("settings");
  return (
    <button
      type="button"
      aria-label={visible ? t("account.password.hide") : t("account.password.show")}
      aria-pressed={visible}
      onClick={onToggle}
      className="grid size-9 place-items-center rounded-full text-ink-soft hover:bg-surface-2"
    >
      {visible ? <EyeOff className="size-5" /> : <Eye className="size-5" />}
    </button>
  );
}

/** A password input with a show / hide toggle. */
export function PasswordField(props: Omit<TextFieldProps, "type" | "trailing">) {
  const [visible, setVisible] = useState(false);
  return (
    <TextField
      {...props}
      type={visible ? "text" : "password"}
      trailing={<VisibilityToggle visible={visible} onToggle={() => setVisible(!visible)} />}
    />
  );
}

/** `PasswordField` for a field of a form (`components/ui/form`). */
export function FormPasswordField(
  props: Omit<ComponentProps<typeof FormTextField>, "type" | "trailing">,
) {
  const [visible, setVisible] = useState(false);
  return (
    <FormTextField
      {...props}
      type={visible ? "text" : "password"}
      trailing={<VisibilityToggle visible={visible} onToggle={() => setVisible(!visible)} />}
    />
  );
}
