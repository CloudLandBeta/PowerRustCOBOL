<!--
SPDX-License-Identifier: Apache-2.0
Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors

Licensed under the Apache License, Version 2.0.
See the LICENSE file in the project root for full license information.
-->

# PowerRustCOBOL — Bug Tracker

> **How it works**
> - `tools/check_bugs.sh` (or the daily scheduled scan) runs `cargo check --workspace` and
>   parses every `error[…]` line into this file.
> - A new bug gets a unique ID (`BUG-NNN`), the detection date, the affected crate, the Rust
>   error code, and a one-line summary.
> - When a bug is fixed, it is moved to the **Resolved** table and the fix is summarised in
>   `CHANGELOG.md` under the next version entry.
> - Run `./tools/check_bugs.sh` manually or from a scheduled job; it exits `1` when
>   open bugs remain (suitable for CI or an external notifier you wire up).

---

## Open Bugs

| ID | Detected | Crate | Error | Summary |
|----|----------|-------|-------|---------|

---

## Resolved Bugs

| ID | Detected | Fixed | Crate | Error | Summary | Fix |
|----|----------|-------|-------|-------|---------|-----|
| BUG-002 | 2026-09-14 | 2026-09-14 (1.70.20) | cobolt-runtime | runtime | `FUNCTION LENGTH` measured the value instead of the declaration on numeric items. | `interpreter.rs` — the `LENGTH` arm now asks `declared_length()` first, which reads the item's declared width from the environment; literals and expressions still fall through to the value. Regression test: `tests/test_function_length.rs`. |
| BUG-003 | 2026-09-25 | 2026-09-26 (1.70.251) | cobolt-bench | `E0599` | The benchmark did not compile: `ReadOnlyTable::get` is a method of redb 4's `ReadableTable` trait, which was not imported. | `crates/cobolt-bench/src/main.rs` — `use redb::ReadableTable;` in the random-read benchmark. `cargo check --workspace --all-targets` reports no errors. |
| BUG-001 | 2026-09-14 | 2026-12-23 (2.1.244) | cobolt-runtime | runtime | `USAGE` was parsed and then ignored: `COMP-3`, `PACKED-DECIMAL`, `BINARY`, `COMP` and `COMP-5` items were stored as DISPLAY digits, so a record holding one was byte-incompatible with other COBOL. | `cobolt-ast/src/storage.rs` (new) gives each computational item its size and its bytes; the record layout, groups, `REDEFINES`, `RENAMES`, reference modification, keys, `LENGTH`, the `.cidx` lengths and the FD text use it. A file of the old form is refused with status 39. The bytes equal GnuCOBOL 3.2's (`-fbinary-size=2-4-8`) and the WebAssembly module's. Regression test: `tests/test_usage_storage.rs`. |
| BUG-004 | 2026-10-10 | 2026-12-23 (2.1.244) | cobolt-runtime | runtime | `COMP-1` / `COMP-2` items in an `FD` record took no bytes: a `WRITE` put the value over the next field and a `READ` corrupted it. | The same layout: 4 and 8 bytes, IEEE 754, low-order byte first. Regression test: `tests/test_usage_storage.rs`, `a_floating_point_item_leaves_its_neighbour_alone`. |
| BUG-007 | 2026-12-23 | 2026-12-23 (2.1.245) | cobolt-runtime | runtime | A sequential `READ` or a `START` of a `STORAGE IS MEMORY` indexed file copied the whole key list each time, so reading a file of a million records never finished. The position was a primary key only: a scan by an alternate key lost its place when its record was deleted or moved, and a `DELETE` by key looked for the `RECORD KEY` among the alternate values (status 23). | `indexed.rs` — the position is now the entry's exact place in the key of reference (`Place`), stepped with one lookup. `test_indexed_position.rs` holds the engine to a sorted model. |
| BUG-010 | 2026-12-23 | 2026-12-23 (2.1.246) | cobolt-runtime | runtime | **Records skipped, repeated, or an early end of file**, disk engine (the default): the sequential position was a slot in an index page, and a change to another record moved the slots. Read 010 and 020, `DELETE` 010 by key: `READ NEXT` gave 040 and missed 030. | `indexed_disk.rs` — the position is the entry's whole key (`Place`); the slot is only used while it still holds that key. `test_indexed_position.rs` holds the memory and disk engines to a sorted model. |
| BUG-008 | 2026-12-23 | 2026-12-23 (2.1.247) | cobolt-runtime | runtime | **Records skipped**, redb engine: reading by an alternate key `WITH DUPLICATES`, a `DELETE` of the current record or a `REWRITE` that changed any of its alternate keys made the next `READ NEXT` or `READ PREVIOUS` skip the rest of the records with the same value. A `REWRITE` also moved the record to the end of its set in the alternate keys it did not change. | `indexed_redb.rs` — the position is the whole index entry (`Place`), and the step goes by the order of the entries; the `seq` table keeps one sequence per alternate key once they differ. `test_indexed_position.rs` now holds the redb engine to the sorted model too, with two alternate keys. |
| BUG-009 | 2026-12-23 | 2026-12-23 (2.1.248) | cobolt-runtime, cobolt-wasm-rt | runtime | `START … KEY IS LESS THAN` (or `<=`) on an alternate key `WITH DUPLICATES` found the first record of the value on the memory and redb engines and in a browser module, and the last one on the disk engine. | The last one is right: `StartOp::dir` (`indexed.rs`) says from which end a START enters a duplicate set, and both engines use it. `test_indexed_position.rs` checks every relation on the alternates. |
| BUG-011 | 2026-12-23 | 2026-12-23 (2.1.248) | cobolt-runtime, cobolt-wasm-rt | runtime | `READ PREVIOUS` right after a `START`, disk and memory engines and browser modules: gave the record two places before the one the `START` found, AT END when there was none, or the last record of the file. A record written between the `START` and a `READ NEXT` could be delivered in its place. | A `START` kept the record before the one it found; it now keeps that one, marked as not read yet (`Place::read`). `test_indexed_position.rs` reads both ways after a `START`; `remote_indexed_file.rs` had the wrong answer as its expected one. The browser engine (`idx.rs`) keeps its place the same way, and `memory_files.rs` holds it to the interpreter over random programs. |
| BUG-005 | 2026-10-10 | 2026-12-23 (2.1.250) | cobolt-runtime | runtime | `FUNCTION BYTE-LENGTH` of a `USAGE DISPLAY` numeric item measured the VALUE, not the declaration: 10 for `PIC 9(7)V99 VALUE 1234567.89`, 4 with no `VALUE`, where 9 is right. `FUNCTION LENGTH` and `BYTE-LENGTH` of a numeric table element did the same. | `interpreter.rs` — `BYTE-LENGTH` asks `declared_length()` before the value, as `LENGTH` does, and `declared_length()` measures a subscripted item too. Regression test: `tests/test_function_length.rs`, 20 items, each checked against GnuCOBOL 3.2. |
| BUG-012 | 2026-12-24 | 2026-12-24 (2.1.255) | cobolt-project-tools | web build | A Web or Mobile application started at the first form of the project's list, not at the one marked as the main form. Found on the iPhone simulator, with a sign-in form listed first. | `web/generator.rs` — `main_form_first` reads the designation (`main_form_guard`), as the Desktop Build does. |
| BUG-013 | 2026-12-24 | 2026-12-24 (2.1.256) | cobolt-web-bundle, part insight | insight page | The pages' tabs and the filters of a published insight were black on whatever the form shows behind the page: unreadable on a dark form. The page had no color of its own, though the Studio shows it, and checks its contrast, as dark. | `look::page_colors`: the page paints its canvas color, or the default dark one, and writes on it in the ink that reads best. |
| BUG-014 | 2026-12-24 | 2026-12-24 (2.1.258) | cobolt-server | backend | A Backend that stopped dropped most of its open connections without the close frame that says it is going away (1001): 38 of 60 in the test. | `serve.rs` — `run` waits for the open connections to end, at most 2.5 s, before its runtime goes. |
| BUG-015 | 2026-12-24 | 2026-12-24 (2.1.260) | ureq, cobolt-runtime | runtime, backend, IDE | On macOS, the answer of a server that closed the connection without reading the whole request was lost (*Invalid argument*), and some calls ended the program: `POST`, `PUT` and every other request with a body. | `crates/ureq` — ureq 2.12.1 vendored: a timeout that the system refuses to set on a closed connection no longer fails the read. |
| BUG-016 | 2026-12-24 | 2026-12-24 (2.1.260) | cobolt-project-tools | web Preview, IDE | On macOS, with the traffic inspector on, an answer larger than the connection's send buffer ended the page's connection. | macOS hands the listener's non-blocking mode to an accepted connection; the inspector now sets it back (`web/inspector.rs`). |
| BUG-017 | 2026-12-24 | 2026-12-24 (2.1.267) | cobolt-compiler, cobolt-server | check | A literal `CALL` from one program of a Backend to another was reported as an error, though it worked at run time. | The names a `CALL` may reach were always the Common Code; for a source of `backend/` they are now the Backend's own programs (`cobolt_server::backend::callable_programs`), the ones the run carries. Test: `common_code_names_are_the_programs_that_would_be_linked`. |
| BUG-018 | 2026-12-24 | 2026-12-24 (2.1.271) | cobolt-insight-draw | Insights | An axis whose values lie close together printed one number at several of its lines (*24K, 24K, 24.1K*). | A tick was written with one decimal of its unit, or two in full, whatever the axis's step. `Scale::tick` writes the decimals the step needs. Test: `no_two_ticks_of_an_axis_read_alike`. |
| BUG-019 | 2026-12-24 | 2026-12-24 (2.1.273) | cobolt-insight-studio | Insight Studio | Two quick changes in the Studio, such as a sheet's width and then its height, kept only the second: it put back what the first had changed. | Each change was worked out from the draft on the page, before the answer to the change before it. The Studio now makes them one at a time (`inTurn`, `studio/web/index.js`). Test: `themes_controls_places_and_movement_work_as_a_developer_uses_them`. |
| BUG-020 | 2026-12-24 | 2026-12-24 (2.1.275) | cobolt-compiler | Insights, Build | A built desktop application did not show its insights with their data: from the default Build the Viewer showed only the insight's summary, and from a Cargo Build the visuals said that no Backend was configured, unless a program of the application called the Backend. | The runner was built without the web view and the Backend client, and a Cargo Build linked the client only for a program's own remote call. The runner now has both, and starts the client when a form shows an insight (`insight_viewer`, `runtime_features.rs`), as a Cargo Build does. Tests: `a_viewer_showing_an_insight_links_the_web_view_and_no_other_does`; by hand, `a_built_applications_viewer_reads_the_insights_data` on both paths. |
| BUG-021 | 2026-12-24 | 2026-12-24 (2.1.275) | cobolt-compiler | Build | An application built with the runner did not start when its main form's name was not its file's (`SALES-DASHBOARD` in `SalesDashboard.cfrm`): *The program inside this file is damaged*. | The Build wrote the file's name as the form to start at; the runner knows its forms by their own names. Test: `desktop_wasm_build`, the project `prcname`. Opening another form by either name: BUG-022. |
| BUG-022 | 2026-12-24 | 2026-12-24 (2.1.277) | cobolt-compiler, cobolt-runner, cobolt-cli, web player | Run, Build, web | A form whose name is not its file's (`ORDERS-FORM` in `OrderList.cfrm`) opened by its file's name in Run and in a Cargo Build, and by its own name in an application built with the runner and in the browser: a program or a menu written for one failed in the other. With the runner, such a form could also show the menu of another form that had a SideMenu of the same id. | Run and the Cargo Build look forms up by file, the module's manifest held only the form's own name, and the menus are kept by file. Every way now takes both names, the file's first, as one form: the manifest records the file's name when it differs, and the form host asks its glue for the one name it knows a form by. Tests: `runner_shell_hosts::a_form_opens_by_its_files_name_or_by_its_own`, `nav_tests`, `form_gui`. |
| BUG-023 | 2026-12-24 | 2026-12-24 (2.1.278) | cobolt-runtime | Indexed files | Writing many records to a `STORAGE IS DISK` file in one transaction was slow: 38 s for 400,000 records with two alternate keys. | Every key looked up or inserted decoded whole index pages into lists; each megabyte changed was synced to the disk twice more than it needed; and with keys in no order the small write set sent the same pages out and read them back many times. Pages are now searched and changed in place, a spill relies on its journal, which is on disk first, and the write set grows with the transaction. Same files, same recovery. Tests: `indexed_disk::a_crash_that_loses_a_spills_pages_is_undone`, `index_pages_changed_in_place_are_the_ones_the_nodes_encode_to`. |
| BUG-024 | 2026-12-24 | 2026-12-24 (2.1.279) | cobolt-server, cobolt-project-tools | Backend, Package | **Security.** With `[auth] local_os_user = true` and `[server] allow_missing_origin = true`, a Backend behind a reverse proxy ran calls from the network that carried no token as the computer's own user. | The Backend took a loopback connection with no `Origin` for a program on the computer, and a proxy is one. The user is now lent only when the `Host` names the loopback and no proxy header is present, and Package Project refuses the setting. Tests: `loopback` (`a_local_backend_answers_a_call_with_no_token_as_the_computers_user`), `os_user`, `every_setting_the_package_cannot_install_is_refused_naming_it`. |
| BUG-025 | 2026-12-24 | 2026-12-24 (2.1.284) | cobolt-insight-draw | Insights | A column or bar chart of one measure drew each column to the left of its label, in the space of two, and a column as tall as the chart lost its value. | It used the spacing the chart controls keep for one or two series side by side. Insights stack their series, so one measure now takes the centre of its place, as a stack does. The chart controls are as they were. Tests: `visuals` (`a_column_stands_over_its_label_and_the_tallest_keeps_its_value`) and the golden pictures. |
| BUG-026 | 2026-12-25 | 2026-12-25 (2.1.293) | cobolt-web-bundle | Web Build, deployment kit | The `Dockerfile.backend` the complete Web Build writes could not be built. | It copied the program to `/app/backend` and the settings into the folder `/app/backend/`: one path as a file and as a folder. The data folder also belonged to root, which the image's account cannot write. Found by reading it; `docker build` itself has not been run. |
| BUG-027 | 2026-12-25 | 2026-12-25 (2.1.298) | cobolt-insight, cobolt-insight-draw | runtime | An insight visual whose dimension was also its value, counted (Channel by Count of Channel), came out empty: both columns of the answer had the field's name and the drawing read the first. Highest first ordered by the names, and a table headed the dimension with the count's caption. | `cross.rs` names a dimension counted beside itself `<name>_counted` (`fields::answer_name`), in the answer and in ORDER BY; `measured` finds a measure slot's column, an older Backend's too; the table and Explain head a dimension with its own label. Tests: `cross_a_dimension_in_a_value_slot_is_counted_for_that_visual_only`, `a_dimension_counted_beside_itself_draws_its_counts`. |
| BUG-028 | 2026-12-25 | 2026-12-25 (2.1.302) | cobolt-web-bundle, cobolt-web-player | Insights | A filter changed twice in a row could leave the first answer on the screen: when the Backend answered the older question after the newer one, the visual showed older data under the newer filter. | The page and the Studio's canvas placed each answer as it came. Each visual now keeps which question was its last, and an answer to any other is dropped. Test: `insight_filters_chrome` (`a_late_answer_does_not_replace_a_newer_one`). |
| BUG-029 | 2026-12-25 | 2026-12-25 (2.1.308) | cobolt-project-tools | Package | **Package** refused an application whose `[identity] cookie_key` comes from a variable or a file: *identity.cookie_key: not a 32-byte key*. | The settings are checked with a value standing in for each secret, and `harmless` is 6 bytes as base64. The stand-in is now 64 hexadecimal digits, a key as well. Test: `the_settings_are_checked_with_secrets_that_are_also_keys`. |
| BUG-030 | 2026-12-25 | 2026-12-25 (2.1.309) | cobolt-project-tools, cobolt-server | Web Build, Authentication | An Authentication control with `Mode` `Auto` showed its own user name and password with Keycloak or Entra, which sign in on their own page. | The Build copied the reCAPTCHA site key from `[identity]` into the page but not the flow, so `config.json` always said `in-app`. `BuildIdentity` now carries the flow. Test: `the_backends_sign_in_flow_reaches_the_bundle_config`. |
| BUG-031 | 2026-12-25 | 2026-12-25 (2.1.310) | cobolt-server, cobolt-web-bundle | Backend, nginx | Behind nginx, a sign-in on the provider's page was refused, and every visitor's sign-in attempts were counted as one visitor's. | The Backend ignored `X-Forwarded-Proto`, so the address to return to was `http://`, and it counted by the proxy's own address. It now reads both headers (`X-Real-IP` from a proxy on this computer only), and the nginx sites send the second. Tests: `a_proxy_on_this_computer_says_who_asked_and_how`, `the_identity_routes_log_no_token_password_code_or_cookie`. |
| BUG-032 | 2026-12-25 | 2026-12-25 (2.1.311) | cobolt-compiler, cobolt-project-tools, cobolt-server, cobolt-web-bundle | Package, Backend | An installed Backend could not reach the project's SQL connections: each data source on one answered 90, *could not be read (SQLSTATE 08001)*. | Neither the Backend's Build nor the package wrote `sql-connections.toml`, and a Backend made with Cargo (one with `[identity]`) did not read it. The Build writes it in `bin/`, the package carries it beside `backend.toml`, the installer never overwrites it, and both engines read it. Tests: `the_sql_connections_go_beside_backend_toml`, `the_sql_connections_are_installed_once_and_the_operators_file_stays`, `the_deployment_file_is_beside_the_program_or_beside_its_bin_folder`. |
| BUG-033 | 2026-12-25 | 2026-12-25 (2.1.313) | cobolt-server | Web Preview | A project that writes `[identity] origins` could not sign in from the Preview: the provider's page never opened (400, *That return address is not allowed*). | The development run replaced `[server] allowed_origins` with the Preview's address but left `[identity] origins` as written for the site. It now adds the Preview's address there too. Test: `the_previews_page_may_sign_in`. |
| BUG-034 | 2026-12-25 | 2026-12-25 (2.1.314) | cobolt-runtime | INSPECT, Visual Insights | `INSPECT … TALLYING` tried every operand at every position of the item, so a data program that looks at each value of 1,024 positions twice spent nine tenths of a dashboard's query there: seconds for a few thousand rows. | The shared scan of a tallying series moved one position at a time. It now goes from one position an operand may match to the next, and ends when none is left; what each operand counts is the same. `INSIGHT-ROW` also decoded and trimmed the row's whole field, 64 KB or more, one character at a time; both go a block at a time now. Tests: `a_rows_padding_is_cut_and_nothing_else`, `a_long_items_series_counts_what_it_did`; 720 random series give the same counts before and after. |
| BUG-035 | 2026-12-25 | 2026-12-25 (2.1.314) | cobolt-runtime | INSPECT | A series that names one counter twice (`TALLYING N FOR ALL "A" N FOR ALL "B"`) kept only the last operand's count: 13 for 15. | Each `counter FOR` phrase started its own count from the counter's value and stored it. Both add to the counter now. Test: `a_counter_named_twice_gets_both_counts`. |
| BUG-036 | 2026-12-26 | 2026-12-26 (2.1.314) | cobolt-runtime, cobolt-wasm-rt | STRING, MOVE | `STRING … WITH POINTER P` with `P` below 1 wrote at the start of the item instead of overflowing, and `MOVE ZEROS TO X(3:4)` filled one position and left spaces in the other three. | The pointer was raised to 1 before it was checked; now nothing is transferred and `ON OVERFLOW` runs, in the browser too. A figurative constant takes the length of the part it is moved to. Both also write in place, without copying the whole item. Tests: `test_string_part_of_item.rs`, `parity_gaps.rs`. |
| BUG-037 | 2026-12-26 | 2026-12-26 (2.1.314) | cobolt-indexed | Indexed files | A field described on one line with `PIC S9(9)V99 COMP-3` got a picture with the usage glued to it, so its values were read wrong. | The clauses of a record's text were found by searching for their words. They are read one word after the other now. A `.cidx` that was saved with such a picture keeps it: choose the field's picture again. Tests: `raw_text.rs`. |
| BUG-038 | 2026-12-26 | 2026-12-26 (2.1.314) | cobolt-insight, cobolt-insight-draw | Visual Insights | A visual changed from one kind to another could refuse to draw because of a field left in a slot the new kind does not show. | Every filled slot was asked of the answer. The slots a kind only keeps are left out when it is drawn and explained. Test: in `treemap.rs`. |
| BUG-039 | 2026-12-26 | 2026-12-26 (2.1.314) | cobolt-insight-draw | Visual Insights, Map | The names and values of small neighboring regions were written over each other. | Each region's words were placed with no regard for the others'. The largest region is written first; one that would be over it loses its value, then its name for its code, then its words, which its tooltip still says. Test: `the_names_of_a_map_are_never_over_each_other`. |
| BUG-040 | 2026-12-26 | 2026-12-26 (2.1.314) | cobolt-web-preview | `insight_render`, `render_form` | A picture of an insight sometimes failed with *the script did not finish in its time*, though its Backend had answered. | WebKit holds back what a page that is not on show reads from the network, and a large answer did not arrive in 40 seconds. The helper's page, which is never on show, is no longer held back. Measured: four pages of ten visuals and more that failed each time are drawn in 10 to 13 seconds. No test reproduces it: a small page that reads 3 MB while hidden passes either way. |
| BUG-041 | 2026-12-26 | 2026-12-26 (2.1.317) | cobolt-runtime | runtime | The Print and Save As buttons of a Viewer's toolbar did nothing for an insight on a desktop form: *no document at …*. | The buttons took the `insight:` source for a file. `viewer_door::ask_os` and `save_as_ask` now do what `Print()` and `SaveAsPdf()` do, for the program and for the toolbar. Regression test: `viewer_insight_door.rs`. |
| BUG-042 | 2026-12-26 | 2026-12-26 (2.1.320) | cobolt-form-host | runtime | An insight in the Viewer of a desktop form showed nothing in fullscreen. | The area that fullscreen draws the Viewer in was counted as something above it, and hid the page's web view. `insight_view::areas_above` leaves the Viewer's own area out. Regression test: `a_fullscreen_viewers_own_area_does_not_hide_its_insight`. |
| BUG-043 | 2026-12-26 | 2026-12-26 (2.1.323) | cobolt-project-tools | tools | A `set` step of `run_form` with a number or `true`/`false` set the control's property to an empty text. | The step's `value` was read as a JSON string only, and anything else counted as absent. `script::value_text` writes a number or a truth value as it stands and refuses a list or an object. |
| BUG-044 | 2026-12-26 | 2026-12-26 (2.1.323) | cobolt-forms | tools | `render_form` pictured the controls designed hidden. | `snapshot`'s state answered every control as visible and enabled, the trait's default. It answers what the design says. |
| BUG-045 | 2026-12-26 | 2026-12-26 (2.1.324) | cobolt-ide | IDE menus | A long menu of the IDE ran off the bottom of the window and its last entries could not be reached: *Help → Examples → Insights* with its 16 insights (reported by the operator). | egui's menus have no height limit; they grow with their entries. Every menu, submenu and right-click menu of the IDE opens through `capped_menu`: 70% of the window at most, then the entries scroll inside the box. Tests in `capped_menu.rs`, one of which refuses a menu opened with egui's own call. |
| BUG-046 | 2026-12-26 | 2026-12-26 (2.1.333) | cobolt-web-bundle | installer | An update that failed and was undone left the installed application without its `LICENSE` and `NOTICE` files. | The undo step of each file was "remove it", also when the last run had installed one. The installers (Linux and macOS, Windows) keep the file that was there and put it back. Test `undoing_an_update_puts_the_licence_files_back`; the Windows script is checked as text only. |
| BUG-047 | 2026-12-27 | 2026-12-27 (2.1.336) | cobolt-runtime | AWS controls | When AWS refused a request and quoted it back in its error, the access key id, secret or session token could be in `LastError`, in `Verbose` output and in a log. Values with the usual shape of an AWS key were already hidden; any other, or one written with escapes, was not. The key id was also in the finest level of the log. | The error text was only searched for things that look like a key. Every failure the hosted server sends is now cleared of the very keys the request was signed with, in the ways a server writes them, and the signer no longer logs. Tests `the_keys_sign_for_the_hosted_server_and_reach_no_other_surface`, `a_refusal_that_quotes_the_request_is_told_without_the_profiles_keys` and `a_key_is_hidden_however_the_server_writes_it`. |
| BUG-049 | 2026-12-27 | 2026-12-27 (2.1.302) | cobolt-web-bundle | insight pages, Insight Studio | On a busy computer, the first click after a 3D chart was turned did nothing. On a published page, neither did the first click on a visual after a period was dragged on a line and let go outside the visuals. | The page drops the click that ends a drag. After a turn it stopped dropping with a timer of zero, which a busy page runs after the next click; after a period it stopped only when a click came, and a drag let go elsewhere has none. The next press now ends it in both. Found by the build on GitHub, whose machines are slow. Tests `the_click_after_a_drag_let_go_elsewhere_is_heard` and `themes_controls_places_and_movement_work_as_a_developer_uses_them`, which fail without the fix. |

### BUG-002 — `FUNCTION LENGTH` measures the value, not the declaration ✅ FIXED 1.70.20

**Not a compiler error either**, and found the same way — by `/doc-audit` on
`docs/cobol85-supported-syntax-en.md`, whose line 842 claims "The **complete
COBOL-85 standard intrinsic set** is implemented".

**Measured, differentially, at 1.70.17:**

| Declaration | rcrun | GnuCOBOL 3.2 | Standard |
|---|---|---|---|
| `PIC X(10)` | 10 | 10 | 10 ✅ |
| `PIC X(10) VALUE "AB"` | 10 | 10 | 10 ✅ |
| `PIC 9(7)V99 VALUE 1234567.89` | **10** | 9 | 9 ❌ |
| `PIC 9(7)V99` (no `VALUE`) | **4** | 9 | 9 ❌ |

**Root cause** — `cobolt-runtime/src/interpreter.rs:13642`:

```rust
"LENGTH" => {
    let v = self.eval_expr(&args[0], span)?;          // collapses the item to a VALUE
    let len = match &v {
        CobolValue::String { bytes, .. } => bytes.len(),   // alphanumeric: correct by luck
        _ => v.as_display_string().len(),                  // numeric: length of the RENDERED value
    };
```

`eval_expr` reduces the identifier to a value before anything can look at its
PICTURE. For a `CobolValue::String` the stored byte count happens to equal the
declared width, which is why `PIC X(10)` is right — it is correct by coincidence,
not by construction. A numeric falls to `as_display_string().len()`, so it
measures whatever the item currently holds: `"1234567.89"` is 10 characters, and
an uninitialised item renders 4.

COBOL-85 defines `FUNCTION LENGTH` as the number of character positions **in the
argument** — a property of the declaration, constant at run time for a
fixed-size item. It must be read from the PICTURE (and, per BUG-001, the
`USAGE`), never from the current value.

⚠️ **Do not "fix" the other two `LENGTH` sites.** `interpreter.rs:11969` and
`:12179` implement the member-call extension `x::Length()` / `x::Len()`, which
operates on a **value** and returns its character count. That is its intended
contract and it is correct. Only the `FUNCTION LENGTH` arm at `:13642` is wrong.

**Why nothing caught it.** The NIST **IF (Intrinsic functions)** module stands at
**45/45 on both axes** — the suite does not exercise `LENGTH` against a numeric
item. That is a statement about coverage, not a defect in the suite.

**Doc consequence, parked** alongside BUG-001's, in
`NIST/progress.json` → `syntax-doc-audit-findings-1.70.17`.

**FIXED at 1.70.20.** The `LENGTH` arm now calls `declared_length()` before
evaluating: a bare or qualified name is answered from the environment's declared
width, and everything else — literals, expressions, function results — falls
through to the value, which *is* its own length. Subscripted and
reference-modified arguments deliberately fall through too (a bare table name
reports its whole extent, so `LENGTH(TBL(3))` would have become the size of all
five occurrences).

All ten cases now match `cobc (GnuCOBOL) 3.2` exactly, including the two that
worried the fix: a signed non-separate item holding `-123` stays 4, and
`SIGN IS LEADING SEPARATE` is correctly one wider at 5. Regression test:
`crates/cobolt-runtime/tests/test_function_length.rs`, which deliberately covers
numeric items — a test written with `PIC X` alone would have passed before the
fix and proved nothing.

**NIST gate: green, byte-identical.** Compile 420/420 FAIL 0; execution 383 clean,
PASS 8418 / FAIL 50 / DELETED 96; every module on its baseline. Full
`cobolt-runtime` suite: 872 passed, 0 failed.
