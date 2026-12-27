use chrono::{DateTime, Utc};
use mastodon::vendor::stoplight::{Color, Failure, Light, RunOutcome, State};
use redis::aio::ConnectionManager;
use redis::AsyncCommands;

const NAME: &str = "stoplight-persistence-test";
const COOL_OFF: i64 = 60;

async fn connect() -> Option<ConnectionManager> {
    crate::support::db::redis("redis://127.0.0.1:6379").await
}

fn at(seconds: i64) -> DateTime<Utc> {
    DateTime::from_timestamp(1_700_000_000 + seconds, 0).expect("timestamp")
}

fn failure(class: &str) -> Failure {
    Failure::from_error(class, "boom", at(0))
}

async fn clear(redis: &mut ConnectionManager, light: &Light) {
    for key in [
        light.key_space.key(&["state"]),
        light.key_space.key(&["metrics"]),
        light.key_space.key(&["recovery_metrics"]),
        light.key_space.key(&["locks", "recovery"]),
    ] {
        let _: Result<i64, _> = redis.del(key).await;
    }
}

async fn fail_once(
    redis: &mut ConnectionManager,
    light: &Light,
    now: DateTime<Utc>,
) -> Vec<mastodon::vendor::stoplight::Notification> {
    let (outcome, notifications) = light
        .run::<(), mastodon::vendor::stoplight::Failure, _, _>(redis, now, || async {
            Err(failure("Mastodon::UnexpectedResponseError"))
        })
        .await
        .unwrap();
    assert!(matches!(outcome, RunOutcome::Failed(_)));
    notifications
}

#[tokio::test]
async fn the_light_opens_after_the_threshold_cools_off_and_recovers() {
    let Some(mut redis) = connect().await else {
        return;
    };
    let mut light = Light::new(NAME, COOL_OFF, 3.0);
    light.error_tracking_policy.tracked = vec!["Mastodon::UnexpectedResponseError".to_owned()];
    clear(&mut redis, &light).await;

    assert_eq!(light.color(&mut redis, at(0)).await.unwrap(), Color::Green);

    assert!(fail_once(&mut redis, &light, at(0)).await.is_empty());
    assert!(fail_once(&mut redis, &light, at(1)).await.is_empty());
    assert_eq!(
        light.color(&mut redis, at(1)).await.unwrap(),
        Color::Green,
        "two failures are under the threshold of three"
    );

    let notifications = fail_once(&mut redis, &light, at(2)).await;
    assert_eq!(
        notifications.len(),
        1,
        "the third failure opens the circuit"
    );
    assert_eq!(notifications[0].from_color, Color::Green);
    assert_eq!(notifications[0].to_color, Color::Red);
    assert_eq!(light.color(&mut redis, at(2)).await.unwrap(), Color::Red);

    let (blocked, _) = light
        .run::<i32, mastodon::vendor::stoplight::Failure, _, _>(&mut redis, at(3), || async {
            Ok(1)
        })
        .await
        .unwrap();
    match blocked {
        RunOutcome::Blocked(error) => {
            assert_eq!(error.light_name, NAME);
            assert_eq!(error.cool_off_time, COOL_OFF);
            assert_eq!(error.retry_after, Some(at(2 + COOL_OFF)));
        }
        other => panic!("expected the red light to block, got {other:?}"),
    }

    assert_eq!(
        light.color(&mut redis, at(2 + COOL_OFF)).await.unwrap(),
        Color::Red,
        "the cool-off boundary is exclusive"
    );
    let after = at(2 + COOL_OFF + 1);
    assert_eq!(
        light.color(&mut redis, after).await.unwrap(),
        Color::Yellow,
        "past the cool-off the light probes"
    );

    let (outcome, notifications) = light
        .run::<i32, mastodon::vendor::stoplight::Failure, _, _>(&mut redis, after, || async {
            Ok(7)
        })
        .await
        .unwrap();
    assert_eq!(outcome, RunOutcome::Value(7));
    let colors: Vec<(Color, Color)> = notifications
        .iter()
        .map(|note| (note.from_color, note.to_color))
        .collect();
    assert_eq!(
        colors,
        vec![(Color::Red, Color::Yellow), (Color::Yellow, Color::Green)],
        "one successful probe enters recovery and closes the circuit"
    );
    assert_eq!(
        light.color(&mut redis, at(10_000)).await.unwrap(),
        Color::Green
    );

    clear(&mut redis, &light).await;
}

#[tokio::test]
async fn an_untracked_error_counts_as_a_success_and_a_lock_holder_blocks_rivals() {
    let Some(mut redis) = connect().await else {
        return;
    };
    let mut light = Light::new("stoplight-persistence-untracked", COOL_OFF, 1.0);
    light.error_tracking_policy.tracked = vec!["TrackedError".to_owned()];
    clear(&mut redis, &light).await;

    let (outcome, notifications) = light
        .run::<(), mastodon::vendor::stoplight::Failure, _, _>(&mut redis, at(0), || async {
            Err(failure("OtherError"))
        })
        .await
        .unwrap();
    assert!(matches!(outcome, RunOutcome::Failed(_)));
    assert!(
        notifications.is_empty(),
        "an untracked error is recorded as a success and never opens the circuit"
    );
    assert_eq!(light.color(&mut redis, at(0)).await.unwrap(), Color::Green);

    let (_, opened) = light
        .run::<(), mastodon::vendor::stoplight::Failure, _, _>(&mut redis, at(1), || async {
            Err(failure("TrackedError"))
        })
        .await
        .unwrap();
    assert_eq!(opened.len(), 1);
    assert_eq!(light.color(&mut redis, at(1)).await.unwrap(), Color::Red);

    let probing = at(1 + COOL_OFF + 1);
    let _: () = redis
        .set_ex(light.key_space.key(&["locks", "recovery"]), "rival", 30)
        .await
        .unwrap();
    let (blocked, _) = light
        .run::<i32, mastodon::vendor::stoplight::Failure, _, _>(&mut redis, probing, || async {
            Ok(1)
        })
        .await
        .unwrap();
    assert!(
        matches!(blocked, RunOutcome::Blocked(_)),
        "a yellow light whose recovery lock is held falls back to the red strategy"
    );

    clear(&mut redis, &light).await;
}

#[tokio::test]
async fn a_locked_light_ignores_its_metrics() {
    let Some(mut redis) = connect().await else {
        return;
    };
    let light = Light::new("stoplight-persistence-locked", COOL_OFF, 1.0);
    clear(&mut redis, &light).await;

    let store = light.state_store_for_test();
    store
        .set_state(&mut redis, State::LockedGreen)
        .await
        .unwrap();
    assert_eq!(light.color(&mut redis, at(0)).await.unwrap(), Color::Green);

    store.set_state(&mut redis, State::LockedRed).await.unwrap();
    assert_eq!(light.color(&mut redis, at(0)).await.unwrap(), Color::Red);

    clear(&mut redis, &light).await;
}
