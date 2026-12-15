export function problems(form: Signup): Problem[] {
  const found: Problem[] = [];
  if (form.nameLen === 0) found.push({ kind: "NameMissing" });
  if (form.age < 16) found.push({ kind: "TooYoung", yearsShort: 16 - form.age });
  if (form.passwordLen < 12) found.push({ kind: "PasswordTooShort", missing: 12 - form.passwordLen });
  if (!form.acceptedTerms) found.push({ kind: "TermsNotAccepted" });
  return found;
}

export function isValid(form: Signup): boolean {
  return problems(form).length === 0;
}
