# Changelog

## 0.6.0

### Bezpieczeństwo plików
- **„Zastąp” nie rusza starego pliku, dopóki nowy nie jest w całości skopiowany.** Przerwane kopiowanie, pełny dysk albo zerwana sieć zostawiają stary plik na miejscu.
- Scalanie folderów mówi, których podfolderów nie dało się odczytać. Wcześniej pomijało je po cichu.
- Pliki wypakowane z pobranego archiwum zachowują oznaczenie „z internetu”, więc Windows dalej przed nimi ostrzega.
- Aktualizacja nie przerywa trwającego kopiowania i sprawdza sumę SHA-256 instalatora.
- Awaria jednej operacji na plikach nie zamyka już całego programu.

### Nowe funkcje
- **Ponawianie (Ctrl+Y)** cofniętej operacji.
- **Raport po kopiowaniu**: co pominięto i dlaczego, z możliwością skopiowania listy.
- **Sprawdzanie kopii** (Ustawienia → Ogólne): każda kopia jest porównywana z oryginałem.
- **Wyszukiwarka na bieżąco**: nowe, zmienione i usunięte pliki trafiają do indeksu od razu.
- **Wersja angielska** (Ustawienia → Ogólne; domyślnie według języka Windows).
- **Czytniki ekranu i klawiatura**: opisy dla Narratora i NVDA, `Tab` przechodzi przez przyciski i pola.
- **Dziennik błędów** `dziennik.txt` obok ustawień.

### Zmiany
- Sprawdzanie zajętych nazw przed kopiowaniem działa w tle i nie zatrzymuje okna.
- Scalenie folderów to jedno zadanie w panelu zamiast osobnego dla każdego podfolderu.
- Anulowanie i pauza działają także w środku dużego pliku w archiwum (w RAR nadal między plikami).
- Wypakowane pliki mają oryginalne daty.
- Lista posortowana po rozmiarze układa się na nowo, gdy rozmiary folderów doliczają się w tle.
- Przeciąganie z `Alt` tworzy skrót.

## 0.5.1

### Naprawione błędy
- Cofanie (Ctrl+Z) nie działało, gdy ścieżka folderu była zapisana inaczej niż na dysku (np. inna wielkość liter).

## 0.5.0

### Nowe funkcje
- **Mapa rozmiarów folderów**: kafelki pokazujące, co ile zajmuje. Menu `⋯` lub Ctrl+Shift+M; kliknięcie wchodzi w folder, prawy przycisk pokazuje element na liście.
- **Posprzątaj ten folder**: luźne pliki trafiają do podfolderów Obrazy, Wideo, Muzyka, Dokumenty, Archiwa i Instalatory. Najpierw widać, co zostanie przeniesione, i nic nie jest nadpisywane.
- **Cofanie (Ctrl+Z)**: m.in. przenoszenia, usuwania do Kosza, zbiorczej zmiany nazw i porządkowania.
- **Przywracanie kart** po ponownym uruchomieniu (domyślnie włączone, przełącznik w menu `⋯`).
- **Kopiuj ścieżkę** (Ctrl+Shift+C) i **Otwórz terminal tutaj** (Ctrl+Shift+O).
- **Spakuj do ZIP** z menu pod prawym przyciskiem.
- **Archiwa z hasłem**: przy wypakowywaniu program pyta o hasło.
- **Duplikaty**: „Zaznacz kopie (zostaw po jednej)” i ostrzeżenie przed usunięciem wszystkich kopii.

### Zmiany
- Szukanie duplikatów pomija pliki dostępne tylko w chmurze (np. OneDrive), żeby ich nie pobierać.
- Stare pliki tymczasowe po otwieraniu plików z archiwów są sprzątane przy starcie.

### Naprawione błędy
- Wypakowanie z archiwum mogło nadpisać istniejący plik. Teraz powstaje „nazwa (2)”.
- Zbiorcza zmiana nazw mogła nadpisać inny plik, gdy któryś krok się nie udał.
- „Zastąp” przy wklejaniu mogło wyrzucić do Kosza to, co było właśnie kopiowane.
- Zamknięcie okna w trakcie operacji na plikach mogło ją przerwać bez ostrzeżenia.
- Tagi mogły zginąć przy uszkodzonym `labels.toml` albo przy dwóch otwartych oknach.
- Po „Wstecz” zostawał stary filtr i folder wyglądał na pusty.
- Po wyjściu w górę w dużym folderze mogło zgubić się zaznaczenie.
- Po wytnij i wklej schowek dalej trzymał przeniesione pliki.
- Dało się upuścić pliki na listę wyników albo do wnętrza archiwum.
- Wklejony tekst z nową linią psuł nazwę.
- Argument `/x` w wierszu poleceń był brany za przełącznik, nawet gdy istniała taka ścieżka.

### Znane ograniczenia
- Wejście jak do folderu w archiwum 7z z zaszyfrowaną listą plików pokazuje błąd (wypakowanie pyta o hasło).
