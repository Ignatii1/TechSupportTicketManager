//! Кадр целиком. Slint на Windows рисует в тот же буфер только изменившееся и выводит на экран только эти куски
//! (`i-slint-backend-winit` `renderer/sw.rs`, `present_with_damage`), а картинку скрытого и свёрнутого окна Windows теряет.
//! Тогда окно пустое, и элементы проявляются по одному при наведении (найдено пользователем дважды: после трея — А1,
//! после панели задач — 1.0.2). `repaint-epoch` (фон окна в board.slint зависит от него) + 1 — следующий кадр целиком.
//!
//! Развёртывание из панели задач идёт мимо нашего кода: winit 0.30 шлёт `Resized(0,0)` при свёртывании и `Resized`
//! прежнего размера при развёртывании, `Occluded` на Windows не шлёт. Slint 1.18.1 на нулевой размер сбрасывает буфер,
//! но если, пока окно свёрнуто, в нём что-то поменялось, полный кадр уходит в свёрнутое окно, а после развёртывания
//! менять нечего — кадр пустой. Поэтому — фильтр событий winit на каждом окне (`redraw_after_restore`).

use crate::{CaptureWindow, CentreWindow, MainWindow, SearchWindow, SettingsWindow};
use slint::ComponentHandle;
use slint::winit_030::winit::event::WindowEvent;
use slint::winit_030::{EventResult, WinitWindowAccessor};

/// Окно с `repaint-epoch` (все пять окон приложения).
pub trait Epoch: ComponentHandle + 'static {
    /// Следующий кадр — целиком.
    fn bump(&self);
    /// События, которых ждёт не каждое окно: у окна один фильтр — второй заменил бы первый.
    fn heard(&self, _event: &WindowEvent) {}
}

macro_rules! epoch {
    ($($window:ty $(=> $heard:path)?),*) => {$(
        impl Epoch for $window {
            fn bump(&self) {
                self.set_repaint_epoch(self.get_repaint_epoch().wrapping_add(1));
            }
            $(fn heard(&self, event: &WindowEvent) {
                $heard(self, event);
            })?
        }
    )*};
}
epoch!(MainWindow => super::attach_note::heard, CaptureWindow, SearchWindow, SettingsWindow, CentreWindow);

/// Окно — на экран: спрятанное показать, свёрнутое развернуть, нарисовать целиком.
pub fn on_screen<W: Epoch>(window: &W) {
    let _ = window.show(); // не показалось — говорить об этом негде: сказало бы само окно
    window.window().set_minimized(false);
    window.bump();
}

/// То же — и поверх остальных, с клавишами: человек просил само это окно. Открытому `show` у Slint не делает ничего, и позади доски оно
/// так и осталось бы, будто кнопка не работает. Окно без winit (проверки) — просто на экран.
pub fn come_forward<W: Epoch>(window: &W) {
    on_screen(window);
    let _ = window.window().with_winit_window(|w| w.focus_window()); // нет winit — нечего и поднимать
}

/// Следить за окном: после каждого `Resized` от winit — кадр целиком. Окно без winit (проверки) — ничего не делает.
pub fn redraw_after_restore<W: Epoch>(window: &W) {
    let weak = window.as_weak(); // слабая: окно держит фильтр, фильтр окно — нет
    window.window().on_winit_window_event(move |_, event| on_event(&weak, event));
}

/// Событие winit окна. ponytail: на любой `Resized`, не только на развёртывание: при перетаскивании края размер и так
/// новый — кадр и так целиком, а лишний кадр в свёрнутое окно ничего не стоит. Событие идёт дальше, в Slint.
pub fn on_event<W: Epoch>(weak: &slint::Weak<W>, event: &WindowEvent) -> EventResult {
    if let Some(window) = weak.upgrade() {
        if let WindowEvent::Resized(_) = event {
            window.bump();
        }
        window.heard(event);
    }
    EventResult::Propagate
}
