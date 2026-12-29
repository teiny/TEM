use super::*;

fn form() -> LoginForm {
    LoginForm::prefilled("alice".into(), None)
}

#[test]
fn automatic_bookmark_login_requires_the_correct_account_and_method() {
    let mut password = form();
    assert!(!password.prepare_bookmark(Weak::new(), None).unwrap());
    let entry = |username: &str| Some((username.into(), Zeroizing::new(b" pass phrase ".to_vec())));
    assert!(
        password
            .prepare_bookmark(Weak::new(), entry("other"))
            .is_err()
    );
    assert!(password.secret.is_empty());
    assert!(
        password
            .prepare_bookmark(Weak::new(), entry("alice"))
            .unwrap()
    );
    assert!(password.credentials.filled.is_some() && password.credentials.save.is_none());
    assert!(matches!(password.take_login().unwrap().credentials,
        Credentials::Password(value) if value.as_str() == " pass phrase "));
    assert!(password.secret.is_empty());
    let mut key = LoginForm::prefilled("alice".into(), Some("id".into()));
    assert!(key.prepare_bookmark(Weak::new(), None).unwrap());
    assert!(matches!(key.take_login().unwrap().credentials,
        Credentials::PrivateKey { passphrase, .. } if passphrase.is_empty()));
    assert!(key.prepare_bookmark(Weak::new(), entry("alice")).unwrap());
    assert!(matches!(key.take_login().unwrap().credentials,
        Credentials::PrivateKey { passphrase, .. } if passphrase.as_str() == " pass phrase "));
}

#[test]
fn only_an_opted_in_bookmark_can_save_a_nonempty_secret() {
    let mut form = form();
    form.edit(None, "manual");
    let password = form.take_login().unwrap();
    assert!(form.credentials.secret_to_save(true, &password).is_none());
    form.credentials.save = Some(Weak::new());
    assert!(form.credentials.secret_to_save(false, &password).is_none());
    assert!(form.credentials.secret_to_save(true, &password).is_some());
    form.set_method(true);
    form.set_key_path(Some("key".into()));
    assert!(form.credentials.save.is_none());
    form.credentials.save = Some(Weak::new());
    let empty = form.take_login().unwrap();
    assert!(form.credentials.secret_to_save(true, &empty).is_none());
    form.edit(None, "phrase");
    let key = form.take_login().unwrap();
    assert!(form.credentials.secret_to_save(true, &key).is_some());
}

#[test]
fn credentials_are_scoped_to_the_account_key_role_and_route() {
    let mut form = form();
    let slot = |form: &LoginForm, route| form.slot("host:22", route).unwrap();
    let direct = slot(&form, Scope::Direct);
    let hop = slot(&form, Scope::Jump("b:22", "bob", None));
    let via = slot(&form, Scope::Via("b:22", "bob", None));
    assert_ne!(direct, hop);
    assert_ne!(direct, via);
    assert_ne!(hop, via);
    assert_ne!(via, slot(&form, Scope::Via("c:22", "bob", None)));
    assert_ne!(via, slot(&form, Scope::Via("b:22", "alice", None)));
    assert_ne!(
        hop,
        slot(&form, Scope::Jump("b:22", "bob", Some(Path::new("k"))))
    );
    assert_ne!(direct, form.slot("host:2222", Scope::Direct).unwrap());
    form.username = "ALICE".into();
    assert_ne!(direct, slot(&form, Scope::Direct));
    form.username = "alice".into();
    form.set_method(true);
    assert!(form.slot("host:22", Scope::Direct).is_err());
    form.path = Some("first".into());
    let key = slot(&form, Scope::Direct);
    assert_ne!(direct, key);
    form.path = Some("second".into());
    assert_ne!(key, slot(&form, Scope::Direct));
}

#[test]
fn loading_is_explicit_masked_and_never_overwrites_edits() {
    let mut form = form();
    assert!(form.credentials.save.is_none());
    let read = form.begin_access(false).unwrap();
    form.edit(None, "manual");
    form.complete_access(read, Weak::new(), Ok(Some(Zeroizing::new("stale".into()))));
    assert!(form.secret.as_str() == "manual");
    assert!(form.begin_access(false).is_err());
    form.edit(Some(0..6), "");
    let read = form.begin_access(false).unwrap();
    form.complete_access(read, Weak::new(), Ok(Some(Zeroizing::new("口令".into()))));
    assert!(form.text_for_range(0..2).as_deref() == Some("••"));
    assert!(form.credentials.save.is_none());
    let forget = form.begin_access(true).unwrap();
    form.complete_access(forget, Weak::new(), Ok(None));
    assert!(form.secret.is_empty());
    assert!(form.take_login().is_err());
}

#[test]
fn partially_edited_secrets_remain_bound_to_the_original_unlock() {
    let mut form = form();
    let read = form.begin_access(false).unwrap();
    form.complete_access(read, Weak::new(), Ok(Some(Zeroizing::new("filled".into()))));
    form.edit(Some(0..1), "F");
    assert!(form.credentials.filled.is_some());
    form.edit(Some(0..6), "manual");
    assert!(form.credentials.filled.is_none());
}

#[test]
fn changing_identity_revokes_pending_reads_secrets_and_save_consent() {
    let mut form = form();
    let read = form.begin_access(false).unwrap();
    form.credentials.save = Some(Weak::new());
    form.focus(Field::Username);
    form.edit(None, "2");
    form.complete_access(read, Weak::new(), Ok(Some(Zeroizing::new("stale".into()))));
    assert!(form.secret.is_empty());
    assert!(form.credentials.save.is_none());
    form.focus(Field::Secret);
    form.edit(None, "typed");
    form.focus(Field::Username);
    form.edit(None, "3");
    assert!(form.secret.is_empty());
    form.set_method(true);
    form.edit(None, "phrase");
    form.credentials.save = Some(Weak::new());
    form.set_key_path(Some("key".into()));
    assert!(form.secret.is_empty());
    assert!(form.credentials.save.is_none());
    assert_eq!(form.selection(), 0..0);
}

#[test]
fn missing_mismatched_and_invalid_secrets_are_not_filled() {
    assert!(decode("u", None).is_err());
    for (name, bytes) in [
        ("other", b"valid".to_vec()),
        ("u", vec![]),
        ("u", vec![0xff]),
        ("u", b"bad\n".to_vec()),
    ] {
        assert!(decode("u", Some((name.into(), Zeroizing::new(bytes)))).is_err());
    }
}

#[test]
fn a_different_unlock_cannot_reuse_old_consent() {
    let first = Arc::new(());
    let second = Arc::new(());
    let consent = Arc::downgrade(&first);
    assert!(same_unlock(&consent, Some(&first)));
    assert!(!same_unlock(&consent, Some(&second)));
    assert!(!same_unlock(&consent, None));
    drop(first);
    assert!(consent.upgrade().is_none());
}

#[test]
fn vault_errors_leave_manual_login_available() {
    let mut form = form();
    let read = form.begin_access(false).unwrap();
    form.complete_access(read, Weak::new(), Err(unlock_hint()));
    assert_eq!(form.error, Some(unlock_hint()));
    assert!(form.credentials.pending.is_none());
    form.edit(None, "manual");
    assert!(form.take_login().is_ok());
}
