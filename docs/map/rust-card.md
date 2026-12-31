# The Rust app: the card's panel: similar tickets, the agent's texts, «Ответить…», files and letters, the marking system

The rules word for word as the rounds left them; where the code is now — `docs/map/rust.md` (since 1.20.0 the window's code is split finer than the sections say).

## 1.6.0: «Похожие решённые» in the panel (`src/similar.rs`, `src/words.rs`, `src/export/read.rs`, `src/app/similar.rs`)

- **Everything comes from the base's own files**: `tickets.csv` (`table::read` — by column names, `None` = no table of ours) and the ticket files
  (`export::read` — `text` refuses a path out of the base; `description`, `comments`, `plain` = `export::escape` undone). No server, no model, no index
  and no cache: one table read and at most 90 small files per question, in a thread (20 000 tickets — 0.45 s in release).
- **Rules** (`similar.rs`; the numbers and why — `docs/HISTORY.md` 1.6.0): words without endings (`words.rs`: Snowball Russian, held by
  `tests/golden/stems.tsv` — answers of the reference stemmer), IDF over the solved tickets, two passes (table, then descriptions of the best 60),
  thresholds 0.3 of the title's weight and 0.4 of the best. A word only the question's description has is judged by 30 tickets spread over the base
  (`SPREAD`): the table knows nothing about descriptions, and «кабинет» would count as the rarest word. A title word no solved ticket has: a number
  isn't counted, another word counts as the average of the known ones — a surname or an inventory number must not hide the match. Same titles
  are one line showing a member that scores as the best one (`AS_GOOD`). Solved = `ClosedStatusNames` or `Row::ended` (a closing date or answer). **Change a number only with the sample**: `tests/similar/*.tsv` — every
  question's first answer is right, a question about nothing gets nothing. The sample is made up; real tickets may ask for other numbers.
- **When** (`App::show_similar`, called with every showing of the panel): the question (`Asked`: card, its words, the folder, closed statuses, open
  tickets, `base`) differs from the last one → a pause (`PANEL_PAUSE`), a thread, `Message::Similar`. A late answer is dropped by `generation` (search) and
  `page` (the opened ticket's comments). Another card or folder drops the rows at once; the same card keeps them until the new answer. Files of the base
  changed → `App::similar_again` (a pass, an export, a folder picked in the search window). One reading at a time (`reading`): a dead network drive
  doesn't pile up threads. No base last time → choosing the card or opening the panel asks again (`ask_anew`); a base that couldn't be read
  (`unread`: the folder is gone or the table is there but unreadable) leaves the shown rows alone.
- `CommentRow` (board.slint) is one record of correspondence: the panel's and the opened ticket's. The answer isn't repeated among the comments, and an opened
  row shows it whole from the file: the table keeps 300 characters of it (`said_in`).
- `SimilarRow.text-width` comes from the scroll area as a number: with a width from the layout the height of wrapped lines didn't reach the panel's
  scroll range and its end couldn't be reached.
- Checks: `tests/words.rs`, `similar.rs`, `export_back.rs` (rules), `similar_window.rs`, `similar_layout.rs`, `repaint_similar.rs`.

## 1.9.0: what the agent wrote, on the card (`src/pages.rs`, `src/app/pages.rs`, `src/export/solution.rs`)

- **The agent works on its side** — in the base's git repository; the program calls no model and only reads the files: `answers/<id>.md` (the ticket's answer) and the
  articles — pages under `Knowledge Base` with `ключевые_слова:` in their properties, names on `_` and `.` skipped. The folder's name is a constant: one base.
- **Text** (`pages::page`): the first `# ` is the title (none — the file's name), `## ` starts a section, the text before it is the lead. `line` / `inline` / `links` / `marks` undo what
  Obsidian draws; code between backticks and in fences stays as written, `\\srv\share` keeps both strokes. A table is a line per row, a picture is «(картинка)».
- **Which articles** (`pages::fitting`; the numbers were measured on the real base — `docs/HISTORY.md` 1.9.0): the question's words as in `similar.rs`; a word in the file's name, title,
  keywords, stage, lead or headings counts 1, elsewhere 0.5, a word of the question's description ×0.35; rarity by 60 tickets spread over the table (as if there were
  always 60, so the threshold doesn't depend on the base's size). Among the tickets an article cites none of the same service → ×0.7: this alone took wrong
  articles from 27 % to 4 %. Threshold: 10 points and 0.4 of the question's weight. An article that names the ticket is first, without a threshold.
- **The section** is asked by the thread of «Похожие решённые» (`look_for_similar`: one table read for both; `Answer::Found.pages`, `Fresh`), so the pause, the generation and «one
  reading at a time» are shared. No folder → nothing changes; a table that is there but unreadable (being rewritten, re-saved by Excel) → the answer is taken, the articles stay as they
  were; an answer file that is there but unreadable → the shown one stays and is asked again. `Pages::take` tells that the open page will be drawn anew (changed, gone, moved up): the
  focus of a text in it goes with it → the board gets the keys, if the last text one read was in a row of the base (`Reading.from-base`, not the present focus: an inactive window has none).
- **The answer comes by git while the card is open**: every 20 s (`use_answer_watch` in checks) a thread looks at the file's time and size (`Answer::Stamped`); another one → the
  question is asked again. Not while the base is being read (`settled`): a slow disk would be asked again before it answers, for ever. Not with the panel closed.
- **Slint 1.18.1**: a row changed in a model that is itself bound through a condition or a struct field changed in the same tick stays old on the screen (`repeater.rs`, `row_changed`: the
  instance is marked, the repeater isn't). So `page-sections` and `similar-comments` are bound without `self.mine ? … : []`.
- **`solution`** in `tickets.csv` (`export/solution.rs`): the closing reply if it says anything after questions, requests and stock words are taken out; otherwise the last public reply before
  it that does (two words at least; not the initiator's, not the robot's `IntraService`, not «… согласовал заявку»). Computed from the ticket's file while the table is built
  (`table::solved`), not a property: the files keep their format. `table::read` gives it as `Row.solution`, falling back to `closing_comment`. C# has no such column: checks drop it before comparing.
- `SCHEMA.md` tells the agent what the card shows: `answers/<номер>.md` and the articles (`table::schema`, two lines C# has not).
- `base-index.tsv*` goes into the `.gitignore` of the program's folder when that is in a repository (`files::ignore_in_git`, before the index is written).

## 1.14.0: an answer to Intraservice from the card (`src/reply.rs`, `src/app/reply.rs`, `src/intraservice/write.rs`, `ui/reply.slint`)

- **One place writes.** `App::put_reply` → `Client::change_task`, called only by `reply_checked`, only from the stage `Checking`. `tests/write.rs` reads the sources: `.change_task(` lives in `app/reply.rs` alone, a non-`GET` request in
  `write.rs` alone. The fakes of `tests/common` answer 405 to any write a check has not allowed (`common::writes`) and fail it. A new write is the user's decision, then these two checks.
- **The request**: one `PUT api/task/{id}` with only what changes (`StatusId`, `Comment` + `IsPrivateComment`, `Changed` as the server sent it). Its own agent and connection, no pool, no redirect, no retry, 30 s. `Connected`, the last link of ureq's
  connector chain, tells «not sent» (Refused) from «unknown»: the kind of the error does not. An answer that echoes the comment or the password is neither shown nor logged.
- **The stages** (`Stage`): Reading → Ready → Checking → Sending → (Lost). The button starts `Checking`: the card, then the conversation, are read again — in this order: the other way round a record written in between would be accepted unseen. `reply::news` against what
  was on the screen: anything new → nothing is sent, it is shown and marked; the button and Ctrl+Enter are deaf for 0.7 s then (`unread` in `ui/reply.slint`): the second click of a double click is not «read and pressed again». What goes is what is in the form when the check ends.
- **Lost** — no answer: the ticket is re-read; the words found in it that were not there before (`arrived`) → sent; not found → said, the draft stays, the user decides. Never repeated by the program.
- **A form belongs to its ticket**, not to the selection. Closed with a PUT on its way, it lives on and tells the outcome (the panel's line or a dialog); reopened — the same locked form. Drafts: per number, in memory, forgotten with the account. «Только сотрудники» is not remembered.
  `finish_replies` waits 10 s for a PUT on its way; the rest goes to errors.log — number and reason, never the words.
- **A hand move** (`offer_status` from `move_by_hand` and `on_drop_card` only) opens the form with the column's status when `AllowStatusWrite` is on; `StatusOnMove` of C# wins over the default rule. Nothing to offer → it closes by itself. After such a sending the card stays where it was put.
- Slint traps: the std ComboBox changes under the wheel and picks the first item of a new model — the list «другой…» is ours; Tab selects the whole field, so the next letter would erase the answer; texts in a ScrollView need an explicit width.

## 1.15.0: files of a note, letters (`src/export/notes.rs`, `src/mail.rs`, `src/export/texts_queue.rs`, `src/clipboard.rs`, `src/app/attach_note.rs`)

- **A file is a note's** (`Note.files`, JSON `Files` after `Text`, written only when there are any): names only, a name that is not one plain name is dropped on reading — the board may come by git. It lies in `files/<month>/<ticket>/` as
  «заметка 2026-12-29 14-05-12.png» or «заметка … — письмо.msg» (`OWN_STAMP`, `is_own`). No number in front: `prune_files` and `attachment_id` take a leading number for the server's file.
- **`notes::store`** never replaces: a temporary, then the free name is claimed with `create_new`, then the rename. Over 50 MB, a folder, no base → words. **`drop_files`** removes only names with our exact stamp that no other note of the board names.
- **In the ticket's file** (`Noted::in_file`): under the words, after an empty line (else a table or a quote would swallow the link), a line per file — the attachments' own link (`files::link`); a missing one is «<name> — файла нет», and the card isn't remembered as
  checked, so the link appears with the file. `Noted::told` — what `OPEN.md` says: the words, else the names. The month is that of the ticket's creation, from the properties of its file.
- **Letters** (`mail::words`): MS-CFB + MS-OXMSG and RFC 5322/2045/2047/2231 by hand, no crates. The bytes come from strangers: every read is bounded, a chain is no longer than the file, nesting ≤ 16, no allocation trusts a size from the file; invisible signs go away (they
  would split «пароль» and pass the mask). `texts_queue` reads them without the recogniser, also when it is broken. **`FOR_LETTERS`**: a texts file over `read::LIMIT` (4 MB) is not read at all, so letters that don't fit are marked unread instead.
  Real data (2026-12-29): 31 letters of 31 read in 0.8 s, none of 489 texts files lost or changed a section.

## 1.16.0: asking the marking system from the card (`src/marking.rs`, `src/app/marking.rs`, `src/app/settings.rs`)

- **Rules without the window — `src/marking.rs`.** `numbers(text)`: an order «letters+digits-KIND-year» (Latin look-alikes become Cyrillic) or `WMS`+8–12 digits; a package `00`+20 digits+2–3 signs; a code `01`+GTIN with a right check digit+`21`+a serial of **20 signs, rarely 13** (3 247 of 3 259
  real codes have 20; the rule of 13 would have said «нет» about every one). Digits of zeros only are a sample («проверьте номер (АБ000000-…)» in the server's own refusal, which becomes a note), not a number.
- **`answer(bytes)`** takes a tree of any shape, no deeper than 64: it looks for the known fields wherever they stand, codes come in base64. No data → the server's words, 300 signs at most, the password masked before they are cut. **`summary`** — the lines of the panel and of the note:
  a code of the ticket is «есть» (whole, or 13 signs of the serial when the ticket has no more), «похожий есть, сверьте» (the beginning alone), «нет». Never a false «нет».
- **`Client`**: one `POST`, Basic in UTF-8, no pool, no redirect, no retry, 90 s, 32 MB. 4xx with words is an answer («нет такого»), 401/403 and a page are errors. `check()` — the same request without numbers. `tests/marking.rs` pins the body byte for byte and, by reading the sources, the one place that sends.
- **The section — `src/app/marking.rs`.** `numbers_of` — title, description, notes, the read conversation, counted anew by every `show_panel`. One question in the whole program (`Marking.running`); 0.7 s after an answer the buttons are still off (`REST`: the second half of a double click). The answer goes to
  the card it was asked from, under its number's row (`answers`, in memory till the exit), and into a note when it is a new text; the card is gone → dropped; address, login, password or the mode changed → `settings_changed` forgets the question at once, the late answer finds no owner.
  Rows are updated in place (`put`): a replaced model would lose the focus and the window the keys.
- **Packages** beyond five are «и ещё N», shown by «Показать все»; one with an answer is always shown. Without an order «найдутся в ответе о заказе» is not promised: 140 of the base's 206 tickets with packages name no order.
- **Settings**: `MarkingUrl`, `MarkingLogin`, `MarkingPasswordProtected` after the other own fields, written only when set. The stored password goes only to the server it was typed for: another scheme, host or port → «введите пароль ещё раз»; an emptied address forgets it (else it would leak through the empty
  one). The section is hidden with «Работать с Интрасервисом» off — then its fields are neither checked nor saved.
- Seams of the checks: `App::use_marking`; `tests/common/marking_server.rs` counts connections and requests; `marking_kit.rs` — the board around it.

## 1.18.0: the user's own phrases in the reply form (`src/reply.rs`, `src/app/reply.rs`, `ui/reply.slint`)

- `ReplyPhrases` in `settings.json` (`Settings::phrases()`): none in the file → the usual six (`reply::usual`), an empty list → no row; a list equal to the usual isn't written, so a better usual one reaches everybody who hasn't changed it.
- The settings field is a view of the list: `lines` out, `phrases` in; an untouched field leaves the list of the file alone. A name — up to the first colon within 24 characters, else the beginning of the words.
- A press (`press_phrase`) changes the text by the path of typing (`edit_reply`): the draft, the button's words and the lock follow. `greeting`: the last public author who isn't the user, else the requester; before the first pass the user's name is unknown — nobody is named. `spoke_today` is shared with «Напомнить», whose phrase is the one of that name.

## 1.21.0: queries for the console of 1C (`src/queries.rs`, `src/app/queries.rs`, `QuerySection` in `ui/panel-parts.slint`)

- **The program never goes to 1C.** It copies a query with the numbers of the card, the user runs it in 1C's query console and pastes the answer back as a note. Names of 1C's objects live only in the user's base: none in this repository, its checks and docs use invented ones.
- **A template** (`queries::query`) — `queries/*.md` of the base: `# title`, words, the first fenced block; no code → not a template; `_` and `.` in front, over 64 KB → skipped. A name that begins with 5–7 digits is a query of that ticket alone: it is shown always and first, and says what it lacks.
- **Numbers** (`Numbers::of`): orders, packages, codes — `marking::numbers`; documents — `documents`: 9–11 digits with a zero in front, or 2–4 capitals and 6–9 digits (measured on 519 tickets); not containers, not a piece of anything longer.
- **Placeholders** (`pieces`): `{коды}` → a list of literals, `{коды ПОДОБНО Поле}` → «begins with» for each, `~` before `% _ [ ] ^ ~`. Any other braces are the text: queries for СКД have their own.
- **The answer** (`queries::answer`): cells through « | », 200 rows and 20 000 signs at most and says how many are left out, the secret tail of a code is cut wherever in the line the code stands (`marking::without_tails`). `is_query`: the clipboard still holds the query itself.
- **Read by the thread of «Похожие решённые»** with the agent's answer (`Answer::Found.pages`); the 20-second look compares `queries::state` too, so a new query appears in an open card. An answer of that look that comes while the base is being read is dropped (`answer_stamped`: it would
  throw the reading away, and on a slow disk for ever).
- Numbers of an answer don't feed the next query or «Маркировка» (`texts_of` skips the notes that begin with `queries::ANSWER`): an answer lists dozens of strangers.
- `Queries.asked` — the title last copied from each card, till the exit: the answer comes back after other cards were opened.
- **A long text under a condition needs its width as a number** (`TurnRow.words-width`, as `text-width` of the rows of the base): Slint 1.18.1 doesn't give the height of a wrapped text inside a conditional `VerticalLayout` component to the layout above, and the sections below climb onto each other.
- Checks: `tests/queries.rs` (rules), `tests/queries_app.rs` (the window; on `paste_kit.rs`).
