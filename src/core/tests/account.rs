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

/// Never send `Ask::SignOut` in a test: it deletes the real sign-in from the keyring.
#[tokio::test(flavor = "multi_thread")]
async fn the_next_account_doesnt_get_the_last_ones_phone_and_queue() {
    let (core, heard, _seen, _cmds) = pretend(|_, _, _| token()).await;
    *lock(&core.route) = Some(phone());
    *lock(&core.state) = at("spotify:track:a", 1_000);
    *lock(&core.queue) = vec![named("queued")];
    forget_account(&core);
    assert!(!core.is_playing_elsewhere());
    assert!(lock(&core.queue).is_empty() && lock(&core.state).track.is_none());
    let news: Vec<_> = heard.try_iter().collect();
    // The window says nothing about the change of device once it knows about the sign-out.
    assert!(matches!(news[0], News::SignedOut));
    assert!(news.iter().any(|n| matches!(n, News::Route(None))));
    assert!(
        news.iter()
            .any(|n| matches!(n, News::Queue(queue) if queue.is_empty()))
    );
    done(&core);
}
