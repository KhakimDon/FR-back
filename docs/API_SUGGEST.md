# `GET /api/suggest` — подсказки адресов

Эндпоинт возвращает подсказки адресов и организаций для поля «Откуда / Куда»
(как в приложении такси). Это **прокси к внутреннему API Яндекс.Такси**
(`persuggest`): наш сервер сам подставляет куки, CSRF-токен и заголовки, а клиенту
отдаёт либо упрощённый список, либо сырой ответ Яндекса.

- **Код:** `src/suggest.rs` (хендлер), `src/yandex.rs` (авторизация и запрос к Яндексу)
- **Роут:** `src/main.rs:237` → `.route("/api/suggest", get(suggest::suggest))`
- **Swagger:** http://localhost:3000/swagger-ui/ (тег `suggest`)

---

## Как это работает (поток данных)

```
Клиент (браузер/фронт)
   │  GET /api/suggest?part=oltin&lat=..&lon=..
   ▼
Back (Rust / Axum)  ── src/suggest.rs::suggest()
   │  1. Собирает JSON-тело запроса (part / position / type)
   │  2. Выбирает upstream-URL: suggest (есть текст) или zerosuggest (пусто)
   ▼
src/yandex.rs::post_json()
   │  3. Берёт CSRF-токен из кэша (или запрашивает новый)
   │  4. POST на ya-authproxy.taxi.yandex.ru с куками и заголовками
   │  5. На 401 — обновляет CSRF и повторяет один раз
   ▼
Яндекс.Такси  persuggest API   ←── ИСТОЧНИК ДАННЫХ
   │  Возвращает JSON со списком results[]
   ▼
Back  ── to_suggestions(): упрощает JSON (или отдаёт raw)
   ▼
Клиент  ← { "results": [ ... ] }
```

### Откуда реально берутся данные

Наш сервер **ничего не хранит и не считает сам**. Все подсказки приходят из
приватного API Яндекс.Такси (тот же, что использует веб-версия «Turbo App»):

| Ситуация | Upstream URL |
|----------|--------------|
| Введён текст (`part` не пустой) | `https://ya-authproxy.taxi.yandex.ru/4.0/persuggest/v1/suggest` |
| Текст пуст (фокус на поле) | `https://ya-authproxy.taxi.yandex.ru/4.0/persuggest/v1/zerosuggest` |

Константы: `SUGGEST_URL`, `ZEROSUGGEST_URL` в `src/suggest.rs:10-12`.

- **`suggest`** — «живые» подсказки во время набора текста.
- **`zerosuggest`** — то, что показывается, когда поле только получило фокус:
  недавние / сохранённые / рекомендованные места (`Дом`, `Работа` и т.п.).
  Именно поэтому запрос без `part` возвращает личные места аккаунта.

---

## Авторизация к Яндексу

Всё скрыто внутри `src/yandex.rs`. Клиенту `/api/suggest` **никаких токенов
передавать не нужно** — сервер сам подставляет их из `.env`.

Используемые переменные окружения (`Back/.env`):

| Переменная | Назначение |
|------------|------------|
| `YANDEX_COOKIE` | Сессионные куки аккаунта Яндекс (`Session_id`, `yandexuid`, …). Главный секрет. |
| `YANDEX_USERID` | Заголовок `x-yataxi-userid`. |
| `YANDEX_PHONE_ID` | Заголовок `x-personal-phone-id`. |
| `YANDEX_AUTHORIZATION` | OAuth-токен (опционально, если не через куки). |

### CSRF-токен (автоматический)

1. При первом запросе сервер делает `POST https://ya-authproxy.taxi.yandex.ru/csrf_token`
   с куками и достаёт поле `sk` (это и есть токен) и `max-age-seconds`.
2. Токен кэшируется в памяти (`AppState.csrf`, `RwLock`) до `expires_at − 60с`.
3. Дальше он идёт в заголовке `x-csrf-token` при каждом запросе.
4. Если Яндекс ответил `401` — токен принудительно обновляется и запрос повторяется
   **один раз** (`post_json`, `src/yandex.rs:137-157`).

Заголовки, которыми сервер маскируется под веб-клиент Turbo App
(`src/yandex.rs::send`): `Origin`/`Referer` = `taxi.yandex.ru`, браузерный
`User-Agent`, `x-requested-with: XMLHttpRequest`, `x-taxi`, `Accept-Language: ru`.

> ⚠️ Если куки протухли, `/csrf_token` вернёт не-200, и эндпоинт отдаст `502`
> с подсказкой «likely YANDEX_COOKIE expired, refresh it in .env». Лечится
> обновлением `YANDEX_COOKIE` в `.env` (взять свежие куки из браузера).

---

## Параметры запроса (query string)

| Параметр | Тип | Обяз. | По умолчанию | Описание |
|----------|-----|:-----:|--------------|----------|
| `lat` | `f64` | да | — | Широта точки/карты. Контекст для ранжирования. |
| `lon` | `f64` | да | — | Долгота точки/карты. |
| `part` | `string` | нет | `""` | Введённый текст. Пусто → режим `zerosuggest`. |
| `type` | `string` | нет | `a` | Роль точки: `a` = откуда (pickup), `b` = куда (destination). |
| `raw` | `bool` | нет | `false` | `true` → вернуть сырой JSON Яндекса без упрощения. |

Тело, которое сервер отправляет в Яндекс (формируется в `suggest.rs:127-149`):

```jsonc
// при непустом part → SUGGEST_URL
{
  "action": "user_input",
  "type": "a",
  "client_id": "turboapp-taxi",
  "part": "oltin",
  "position": [69.339294, 41.317902],   // [lon, lat]
  "state": { "accuracy": 0, "location": [69.339294, 41.317902] }
}
```

```jsonc
// при пустом part → ZEROSUGGEST_URL
{
  "type": "a",
  "client_id": "turboapp-taxi",
  "position": [69.339294, 41.317902],
  "state": { "accuracy": 0, "location": [69.339294, 41.317902] }
}
```

---

## Ответ

### Упрощённый (по умолчанию)

`200 OK`, `Content-Type: application/json`:

```json
{
  "results": [
    {
      "title": "улица Олтинтепа",
      "subtitle": "Ташкент",
      "text": "Ташкент, улица Олтинтепа ",
      "short_text": null,
      "position": [69.339294, 41.317902],
      "kind": "address",
      "city": null,
      "street": null,
      "house": null,
      "country": null,
      "uri": "ymapsbm1://geo?data=CgoxNTIyNDkyNDA4Ek..."
    },
    {
      "title": "Цыплята табака",
      "subtitle": "Кафе · улица Олтинтепа, 245",
      "text": "Цыплята табака",
      "position": [69.338898, 41.317898],
      "kind": "organization",
      "uri": "ymapsbm1://org?oid=146490009374"
    }
  ]
}
```

Поля объекта `Suggestion` (маппинг в `to_suggestions`, `suggest.rs:67-102`):

| Поле | Источник в JSON Яндекса | Описание |
|------|-------------------------|----------|
| `title` | `title.text` → fallback `text` | Основная строка (адрес или название организации). |
| `subtitle` | `subtitle.text` | Вторая строка (город / категория). |
| `text` | `text` | Полный адрес. |
| `short_text` | `short_text` | Короткий адрес. |
| `position` | `position` | `[lon, lat]` места. |
| `kind` | `type` | `address` \| `organization` \| `userplace` … |
| `city` / `street` / `house` / `country` | одноимённые | Части адреса (часто `null` — Яндекс не всегда их отдаёт). |
| `uri` | `uri` | `ymapsbm1://…` — идентификатор места для других API Яндекса. |

> Всё, что не удалось распарсить, становится `null`. Это ожидаемо: Яндекс
> заполняет разные поля для адресов и для организаций.

### Сырой (`raw=true`)

Возвращается **как есть** полный ответ `persuggest` (много служебных полей:
`log`, `part`, `flags`, `method_types` и т.д.). Полезно для отладки.

### Ошибки

| Код | Когда | Тело |
|-----|-------|------|
| `502 Bad Gateway` | Любая проблема с Яндексом (протухшие куки, не-JSON, upstream ≠ 2xx) | `{ "error": "..." }` |
| `400 Bad Request` | Невалидные/отсутствующие `lat`/`lon` (не парсятся как `f64`) | ошибка десериализации query |

Маппинг ошибок: `AppError::Upstream → 502` (`src/error.rs:52-54`).

---

## Примеры (`curl`)

```bash
# 1. Живые подсказки по тексту
curl "http://127.0.0.1:3000/api/suggest?part=oltin&lat=41.3179020&lon=69.3392940"

# 2. Точка назначения (type=b)
curl "http://127.0.0.1:3000/api/suggest?part=аэропорт&lat=41.3179&lon=69.3393&type=b"

# 3. Zerosuggest — недавние/сохранённые места (part пуст)
curl "http://127.0.0.1:3000/api/suggest?lat=41.3179&lon=69.3393"

# 4. Сырой ответ Яндекса для отладки
curl "http://127.0.0.1:3000/api/suggest?part=oltin&lat=41.3179&lon=69.3393&raw=true"
```

---

## Разбор исходного запроса из задачи

```
http://127.0.0.1:3000/api/suggest?part=oltin&lat=41.31790200002774&lon=69.33929399999997
```

- `part=oltin` → режим **`suggest`** (живой поиск по тексту «oltin»).
- `lat/lon` → точка в Ташкенте (район улицы Олтинтепа) — используется для
  ранжирования подсказок по близости.
- `type` не задан → `a` (точка «Откуда»).
- `raw` не задан → упрощённый список.

Сервер отправит `POST` на `.../persuggest/v1/suggest` с телом `action=user_input`,
`part="oltin"`, `position=[69.339…, 41.317…]`, добавит куки + CSRF, получит от
Яндекса список адресов/организаций рядом с этой точкой и вернёт их в виде
`{ "results": [...] }`.

---

## Файлы

| Файл | Что содержит |
|------|--------------|
| `src/suggest.rs` | Хендлер, структуры `SuggestQuery` / `Suggestion` / `SuggestResponse`, упрощение ответа. |
| `src/yandex.rs` | `post_json`, `get_csrf`/`fetch_csrf`, `send` — вся авторизация к Яндексу. |
| `src/main.rs` | Регистрация роута и OpenAPI-описание. |
| `src/error.rs` | `AppError` → HTTP-коды, формат `ErrorResponse`. |
| `.env` | `YANDEX_COOKIE`, `YANDEX_USERID`, `YANDEX_PHONE_ID`, `YANDEX_AUTHORIZATION`. |
