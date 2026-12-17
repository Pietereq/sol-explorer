# Eksplorator

Lekki, szybki eksplorator plików dla Windows, napisany w Rust z interfejsem w GPUI.
Inspirowany wyglądem [Arke](https://github.com/Koimsurai/Arke), ale to własny kod: nic nie jest skopiowane
z Arke (ani kod, ani grafiki). Nazwa „Eksplorator” jest robocza.

Główne założenia: okno nigdy nie czeka na dysk ani sieć, rozmiary folderów pokazywane jak rozmiary plików
i duża swoboda w zmianie wyglądu oraz układu.

## Funkcje wersji 1

- Lista szczegółów z wirtualnym przewijaniem (100 000+ plików bez zacięć), sortowanie naturalne, ikony plików.
- Karty w pionowym pasku bocznym; sekcje: karty, ulubione, dyski (z zajętością), ostatnie.
- Pasek ścieżki: klikalne segmenty i tryb wpisywania; wstecz, dalej, w górę.
- Operacje: kopiuj, wytnij, wklej, usuń do Kosza, usuń trwale (zawsze z potwierdzeniem), zmień nazwę,
  nowy folder. Operacje idą w tle przez mechanizmy systemowe, z postępem i anulowaniem.
- Szybki filtr w bieżącym folderze.
- Rozmiary folderów liczone w tle, najpierw dla widocznych wierszy. Wyjątki (liczone dopiero na kliknięcie):
  dyski sieciowe, dyski wymienne, katalog główny dysku systemowego; da się to zmienić w ustawieniach.
  Linki symboliczne i punkty połączenia nie są śledzone; folder bez dostępu daje wynik oznaczony jako
  częściowy (`≥`).
- Motywy (wbudowane: Noc, Dzień, Grafit) i edytor wyglądu oraz układu, zmiany widoczne od razu.
- Skróty klawiszowe do zmiany.
- Otwieranie plików domyślną aplikacją, pełne menu kontekstowe Windows („Więcej opcji Windows…”).
- Współpraca z innymi programami: systemowy schowek w obie strony, przeciąganie plików do i z innych
  aplikacji (pulpit, przeglądarka, Discord, systemowy Eksplorator).

## Wymagania

- Windows 10 lub 11, x64.
- Najnowszy stabilny Rust. GPUI wymaga świeżego kompilatora, więc przed budowaniem:

  ```
  rustup update stable
  ```

## Budowanie i uruchamianie

```
cargo run --release -p ek-app
```

Gotowy plik: `target\release\eksplorator.exe`. Pierwsza kompilacja trwa kilka minut.

Testy:

```
cargo test --workspace
cargo test -p ek-shell -- --ignored   # testy dymne integracji z Windows
```

`ek-core` (logika bez interfejsu) kompiluje się i testuje także na Linuksie: `cargo test -p ek-core`.

Struktura:

| Crate     | Zawartość                                                                   |
|-----------|-----------------------------------------------------------------------------|
| `ek-core` | listowanie, sortowanie, filtr, rozmiary folderów, kolejka operacji, ustawienia |
| `ek-shell` | integracja z Windows: schowek, Kosz, ikony, menu powłoki, przeciąganie        |
| `ek-app`  | okno GPUI, plik wykonywalny `eksplorator`                                   |

## Skróty klawiszowe

Domyślne, zgodne z systemowym Eksploratorem:

| Akcja                         | Nazwa w ustawieniach | Skrót                   |
|-------------------------------|----------------------|-------------------------|
| Kopiuj                        | `copy`               | Ctrl+C                  |
| Wytnij                        | `cut`                | Ctrl+X                  |
| Wklej                         | `paste`              | Ctrl+V                  |
| Usuń do Kosza                 | `delete`             | Delete                  |
| Usuń trwale                   | `delete_permanent`   | Shift+Delete            |
| Zmień nazwę                   | `rename`             | F2                      |
| Nowy folder                   | `new_folder`         | Ctrl+Shift+N            |
| Nowa karta                    | `new_tab`            | Ctrl+T                  |
| Zamknij kartę                 | `close_tab`          | Ctrl+W                  |
| Następna karta                | `next_tab`           | Ctrl+Tab                |
| Poprzednia karta              | `prev_tab`           | Ctrl+Shift+Tab          |
| Wstecz                        | `back`               | Alt+Lewo, Backspace     |
| Dalej                         | `forward`            | Alt+Prawo               |
| W górę                        | `up`                 | Alt+Góra                |
| Odśwież                       | `refresh`            | F5                      |
| Pasek ścieżki (wpisywanie)    | `focus_path`         | Ctrl+L, Alt+D           |
| Filtr                         | `focus_filter`       | Ctrl+F, Ctrl+E          |
| Zaznacz wszystko              | `select_all`         | Ctrl+A                  |
| Pokaż/ukryj ukryte pliki      | `toggle_hidden`      | Ctrl+H                  |
| Ustawienia                    | `open_settings`      | Ctrl+,                  |
| Policz rozmiary folderów      | `compute_sizes`      | Ctrl+Shift+S            |

Skróty zmienia się w ustawieniach (Ctrl+, → Skróty) albo w pliku `settings.toml`, w sekcji `[keymap]`:

```toml
[keymap]
copy = ["ctrl-c"]
focus_path = ["ctrl-l", "alt-d"]
compute_sizes = []        # pusta lista = brak skrótu
```

Akcje, których nie ma w pliku, zachowują skróty domyślne.

## Ustawienia i motywy

- Ustawienia: `%APPDATA%\Eksplorator\settings.toml`
- Motywy: `%APPDATA%\Eksplorator\themes\*.toml`

Oba pliki można edytować ręcznie. Uszkodzony `settings.toml` nie blokuje startu: jest przenoszony do
`settings.toml.bak`, aplikacja startuje z ustawieniami domyślnymi i pokazuje ostrzeżenie. Nieznane pola są
pomijane, brakujące dostają wartości domyślne.

Motyw wybiera się po nazwie (`theme = "Noc"` w `settings.toml`). Własny motyw to plik w folderze `themes`.
Kolory w formacie `"#rrggbb"` lub `"#rrggbbaa"`, rozmiary w pikselach:

```toml
name = "Mój motyw"
radius = 6.0
spacing = 8.0
font_family = "Segoe UI"
font_size = 13.0
row_height = 28.0
# background_image = "C:\\Users\\ja\\Pictures\\tapeta.jpg"
# background_tint = "#13161ccc"

[colors]
bg = "#13161c"
bg_elevated = "#1b1f27"
sidebar = "#0f1217"
text = "#e2e6ed"
text_muted = "#8b94a3"
accent = "#5aa2f7"
accent_text = "#0b1018"
border = "#262c37"
selection = "#213552"
hover = "#1c212a"
danger = "#ef6f6c"
```

Wbudowane motywy leżą w `crates/ek-core/assets/themes/` i są dobrym punktem wyjścia.

## Testy wydajności

Cele: folder ze 100 000 plików — pierwsze pozycje < 100 ms, cała lista < 1 s.

```
cargo run --release -p ek-core --example bench_listing            # 100 000 plików
cargo run --release -p ek-core --example bench_listing -- 20000   # inna liczba plików
cargo run --release -p ek-core --example bench_sizes -- C:\Users  # rozmiar folderu
```

`bench_listing` tworzy pliki w folderze tymczasowym (usuwanym na koniec), mierzy czas pierwszej porcji
i całej listy i wypisuje OK albo ZA WOLNO. `bench_sizes` liczy rozmiar podanego folderu tym samym
silnikiem co aplikacja i wypisuje wynik oraz czas.

## Licencja

MIT.
