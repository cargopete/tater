pub fn problems(form: Signup) -> Vec<Problem> {
    let mut found = vec![];
    if form.name_len == 0 {
        found.push(Problem::NameMissing);
    }
    if form.age < 16 {
        found.push(Problem::TooYoung(16 - form.age));
    }
    if form.password_len < 12 {
        found.push(Problem::PasswordTooShort(12 - form.password_len));
    }
    if !form.accepted_terms {
        found.push(Problem::TermsNotAccepted);
    }
    found
}

pub fn is_valid(form: Signup) -> bool {
    problems(form).is_empty()
}
