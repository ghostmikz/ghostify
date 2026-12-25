//! Tests of signing in.
use super::*;

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_account_goes_back_to_the_sign_in_page_with_the_reason() {
    let (core, heard, _seen, _cmds) = pretend(|line, _, _| {
        if line == "POST /token" {
            token()
        } else {
            (403, json!({"error":{"message":"not registered"}}))
        }
    })
    .await;
    *lock(&core.account) = Account::default();
    on_signed_in(core.clone()).await;
    let news: Vec<_> = heard.try_iter().collect();
    assert!(matches!(
        &news[..],
        [News::SignInFailed(why), News::SignedOut] if why.contains("not registered")
    ));
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_break_during_sign_in_is_explained_until_it_is_over() {
    let (core, heard, _seen, _cmds) = pretend(|line, _, times| match line {
        "POST /token" => token(),
        "GET /me" if times <= 3 => (429, json!({})),
        "GET /me" => (200, json!({"id":"me"})),
        _ => (200, json!({"items":[]})),
    })
    .await;
    *lock(&core.account) = Account::default();
    on_signed_in(core.clone()).await;
    let news: Vec<_> = heard.try_iter().collect();
    assert!(matches!(
        &news[..],
        [News::SignInDelayed(why), News::Account(_), ..] if why.contains("break")
    ));
    done(&core);
}
