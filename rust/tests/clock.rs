//! Часы программы (1.19.0): проверка ставит день и двигает время, а программа это видит. Остальные проверки спрашивают время у тех же часов, и
//! часы, что не ставятся, они бы не заметили: настоящий день сошёл бы за поставленный. Часы — одни на процесс, поэтому проверка одна.

mod common;

use slint::Model;
use std::time::{Duration, Instant};
use ticketboard::app::App;
use ticketboard::{board, clock};

const DAY: Duration = Duration::from_secs(24 * 60 * 60);
const CARD: &str = r#"[{"Id": "00000000-0000-4000-8000-00000000000a", "Title": "Принтер", "Status": "Inbox",
  "CreatedAt": "2031-07-02T09:00:00+00:00", "StatusChangedAt": "2031-07-02T09:00:00+00:00"}]"#;

/// Столько, с запасом на медленную машину.
#[track_caller]
fn about(got: Duration, want: Duration, what: &str) {
    assert!(got >= want && got < want + Duration::from_secs(60), "{what}: ждали {want:?}, вышло {got:?}");
}

#[test]
fn the_program_lives_by_the_clock_a_check_has_set() {
    let _windows = common::window::install();
    let noon = "2031-07-09T12:00:00+00:00".parse::<board::Date>().unwrap();
    let since = |at: board::Date| board::now().signed_duration_since(at).to_std().unwrap();

    assert_eq!(clock::passed(), Duration::ZERO, "пока не двигали — не прошло ничего");
    clock::set(noon);
    about(clock::now().signed_duration_since(noon).to_std().unwrap(), Duration::ZERO, "день поставлен");
    about(since(noon), Duration::ZERO, "и у доски он тот же");
    assert_eq!(clock::passed(), Duration::ZERO, "день поставили, а не подождали");

    // программа: возраст карточки — от поставленного дня, и после полуночи он другой
    let dir = std::env::temp_dir().join(format!("tb-rs-clock-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("tickets.json"), CARD).unwrap();
    let app = App::open(&dir, true).unwrap();
    let age = || app.window.get_columns().row_data(0).unwrap().cards.row_data(0).unwrap().age.to_string();
    assert_eq!(age(), "7 д", "со второго по девятое июля");

    let before = clock::instant();
    clock::advance(DAY);
    about(since(noon), DAY, "прошли сутки: дата");
    about(clock::instant().duration_since(before), DAY, "прошли сутки: секундомер");
    about(clock::instant().duration_since(Instant::now()), DAY - Duration::from_secs(1), "секундомер впереди системного на столько же");
    assert_eq!(clock::passed(), DAY, "столько же прибавят таймерам окна");
    app.tick();
    assert_eq!(age(), "8 д", "и доска пересчитана");
    clock::advance(DAY);
    assert_eq!(clock::passed(), 2 * DAY, "складывается");
    let _ = std::fs::remove_dir_all(&dir);
}
