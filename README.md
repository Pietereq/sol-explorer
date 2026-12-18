# Kometa ☄ Eksplorator

Lekki i bardzo szybki eksplorator plików dla Windows 10/11, w Rust z interfejsem w GPUI.
Okno nigdy nie czeka na dysk ani sieć, a rozmiary folderów widać tak jak rozmiary plików.
Wygląd inspirowany [Arke](https://github.com/Koimsurai/Arke), ale to własny kod: nic nie jest skopiowane z Arke.

## Pobierz

Najnowsza wersja jest w zakładce **[Releases](../../releases/latest)**:

- `Eksplorator-<wersja>-setup.exe`: instalator. Nie wymaga uprawnień administratora, instaluje do
  `%LOCALAPPDATA%\Programs\Eksplorator`, dodaje skrót do menu Start i się odinstalowuje
  (Ustawienia Windows → Aplikacje).
- `Eksplorator-<wersja>-portable.exe`: sam program, bez instalacji.

**Aktualizacje:** zainstalowany Eksplorator sam sprawdza przy starcie i raz dziennie, czy na GitHubie jest
nowsza wersja. Jeśli jest, na dole okna pojawia się pasek „Zainstaluj”: program pobiera instalator, aktualizuje się
i uruchamia ponownie. Ręcznie: Ustawienia → Integracja → Aktualizacje → „Sprawdź teraz”.

## Co potrafi

- **Błyskawiczne wyszukiwanie na wszystkich dyskach** (Ctrl+Shift+F), jak Everything: wyniki w trakcie pisania,
  filtry `ext:pdf`, `size:>10mb`, `data:tydzień`, `typ:folder`, `*.jpg`; wszystkie wyniki jako karta.
- **Szybki podgląd** pod spacją (obrazy, tekst, szczegóły).
- **Karty**: w pasku bocznym lub na dole, Ctrl+Shift+T przywraca zamkniętą, duplikowanie, przeniesienie do nowego okna.
- **Dwa panele** (Ctrl+Shift+D): Shift+F5 kopiuje, Shift+F6 przenosi do drugiego panelu.
- **Drzewo folderów** pod dyskami, samo rozwija się do otwartego folderu.
- **Kolorowe tagi** plików i folderów, z listą w pasku bocznym.
- **Masowa zmiana nazw** (F2 przy kilku plikach): szablon `{name}` `{n}` `{date}` `{ext}`, znajdź i zamień, podgląd na żywo.
- **Kolejka kopiowania**: pauza, wznawianie, konflikty raz dla wszystkich, ponowienie, podsumowanie z prędkością,
  „kto blokuje plik” z zamykaniem programu.
- **ZIP i 7z jak foldery**: otwieranie plików ze środka, kopiowanie, wypakowywanie.
- **Duplikaty** (porównanie zawartości) i **porównywanie dwóch folderów**.
- Rozmiary folderów liczone w tle, widoki jak w Windows (szczegóły, lista, kafelki, ikony), grupowanie,
  okienko podglądu i szczegółów, zaznaczanie prostokątem i polami wyboru.
- Motywy i edytor wyglądu oraz układu, skróty do zmiany, pełne menu kontekstowe Windows.
- Integracja z Windows: foldery i Win+E mogą otwierać Eksplorator zamiast systemowego.

## Nowe wydanie (dla autora)

1. Podbij `version` w `Cargo.toml` (np. `0.3.0`) i zatwierdź zmianę.
2. `git tag v0.3.0 && git push origin main v0.3.0`
3. Workflow „Wydanie” zbuduje program i instalator (Inno Setup) i opublikuje je w Releases.
   Zainstalowane kopie zaproponują aktualizację same.

Instalator lokalnie: `cargo build --release -p ek-app`, potem
`iscc /DAppVersion=0.3.0 /DRepo=Pietereq/kometa installer\eksplorator.iss`.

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
