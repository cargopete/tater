def problems(form: Signup) -> list[Problem]:
    found: list[Problem] = []
    if form.name_len == 0:
        found.append(NameMissing())
    if form.age < 16:
        found.append(TooYoung(16 - form.age))
    if form.password_len < 12:
        found.append(PasswordTooShort(12 - form.password_len))
    if not form.accepted_terms:
        found.append(TermsNotAccepted())
    return found


def is_valid(form: Signup) -> bool:
    return not problems(form)
