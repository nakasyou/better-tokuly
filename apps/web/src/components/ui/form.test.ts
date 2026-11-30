import { Code, ConnectError } from "@connectrpc/connect";
import { FieldApi, FormApi } from "@tanstack/react-form";
import { describe, expect, it } from "vitest";
import { refusalsStay, refuseFields } from "./form";

/** A one-field form whose `email` the server refused, by form-core's order of checks or ours. */
function refusedEmail(validationLogic?: typeof refusalsStay) {
  const form = new FormApi({ defaultValues: { email: "a@example.com" }, validationLogic });
  form.mount();
  // A field form-core checks: one without a rule is never checked, so nothing would clear it.
  const email = new FieldApi({ form, name: "email", validators: { onChange: () => undefined } });
  email.mount();
  form.setFieldMeta("email", (meta) => ({
    ...meta,
    errorMap: { ...meta.errorMap, onServer: "EMAIL_TAKEN" },
  }));
  return email;
}

describe("a server's refusal under a field", () => {
  it("stays when the field is left as it is, and goes when it changes", () => {
    const email = refusedEmail(refusalsStay);
    email.handleBlur();
    expect(email.state.meta.errorMap.onServer).toBe("EMAIL_TAKEN");
    email.handleChange("b@example.com");
    expect(email.state.meta.errorMap.onServer).toBeUndefined();
  });

  it("would go on a mere blur by form-core's own order (1.33.5), which is why it is kept", () => {
    const email = refusedEmail();
    email.handleBlur();
    expect(email.state.meta.errorMap.onServer).toBeUndefined();
  });
});

describe("refuseFields", () => {
  const refusal = () =>
    new ConnectError("too many", Code.InvalidArgument, { "x-tokuly-error": "CAPACITY_INVALID" });

  it("puts the refusal under its field when the field is on screen", () => {
    const form = new FormApi({ defaultValues: { capacity: "10001" } });
    form.mount();
    new FieldApi({ form, name: "capacity", validators: { onChange: () => undefined } }).mount();
    expect(refuseFields(form, refusal(), { CAPACITY_INVALID: "capacity" })).toBeUndefined();
    expect(form.getFieldMeta("capacity")?.errorMap.onServer).toBe("CAPACITY_INVALID");
  });

  it("gives it back for the whole form when the field is folded away", () => {
    const form = new FormApi({ defaultValues: { capacity: "10001" } });
    form.mount();
    const unmount = new FieldApi({ form, name: "capacity" }).mount();
    unmount();
    expect(refuseFields(form, refusal(), { CAPACITY_INVALID: "capacity" })).toBeTruthy();
  });
});
