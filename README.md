# Back — Tasks API (Rust)

Демо-бэкенд на **Rust**: Axum + sqlx + PostgreSQL, со Swagger UI. Без админки.
JWT-авторизация (регистрация / вход / выход / управление аккаунтом) + CRUD задач,
привязанных к пользователю (каждый видит только свои).

## Стек

| Слой        | Технология                |
|-------------|---------------------------|
| HTTP        | [axum](https://github.com/tokio-rs/axum) 0.7 |
| Runtime     | tokio                     |
| БД          | PostgreSQL + [sqlx](https://github.com/launchbadge/sqlx) 0.8 (миграции на старте) |
| Auth        | JWT ([jsonwebtoken](https://github.com/Keats/jsonwebtoken)) + argon2 для паролей |
| Документация| [utoipa](https://github.com/juhaku/utoipa) + Swagger UI |
| Логи        | tracing                   |

## Запуск

1. PostgreSQL должен быть запущен, база создана:

   ```sh
   createdb back_demo
   ```

2. Настройки — в `.env` (уже создан):

   ```env
   DATABASE_URL=postgres://khakim@localhost:5432/back_demo
   HOST=127.0.0.1
   PORT=3000
   ```

3. Сборка и запуск (миграции применятся автоматически):

   ```sh
   cargo run
   ```

- API:        http://127.0.0.1:3000
- **Swagger:** http://127.0.0.1:3000/swagger-ui
- OpenAPI JSON: http://127.0.0.1:3000/api-docs/openapi.json

## Эндпоинты

| Метод  | Путь                  | Auth | Описание                       |
|--------|-----------------------|:----:|--------------------------------|
| GET    | `/health`             |  —   | Проверка живости               |
| POST   | `/api/auth/register`  |  —   | Регистрация (возвращает токен) |
| POST   | `/api/auth/login`     |  —   | Вход (возвращает токен)        |
| POST   | `/api/auth/logout`    |  ✓   | Выход (инвалидирует токен)     |
| GET    | `/api/users/me`       |  ✓   | Текущий аккаунт                |
| PATCH  | `/api/users/me`       |  ✓   | Изменить email/имя/пароль      |
| DELETE | `/api/users/me`       |  ✓   | Удалить аккаунт (+ его задачи) |
| GET    | `/api/tasks`          |  ✓   | Список своих задач             |
| POST   | `/api/tasks`          |  ✓   | Создать задачу                 |
| GET    | `/api/tasks/{id}`     |  ✓   | Получить задачу                |
| PATCH  | `/api/tasks/{id}`     |  ✓   | Частично обновить              |
| DELETE | `/api/tasks/{id}`     |  ✓   | Удалить задачу                 |
| GET    | `/api/drivers/nearest`|  —   | Ближайшие водители (прокси к Яндекс.Такси) |
| POST   | `/api/routestats`     |  —   | Прайс по тарифам для маршрута (прокси, нужны creds в `.env`) |
| GET    | `/api/suggest`        |  —   | Подсказки адресов для инпутов (прокси к persuggest) |
| POST   | `/api/order`          |  —   | Создать заказ: черновик; `?confirm=true` — реальный заказ |
| GET    | `/api/order/{id}`     |  —   | Статус заказа (поиск/водитель/ETA) |
| POST   | `/api/order/{id}/cancel` | — | Отмена заказа |

Токен передаётся заголовком `Authorization: Bearer <access_token>`.
В Swagger UI нажми **Authorize** и вставь токен.

### Примеры

```sh
B=http://127.0.0.1:3000

# регистрация → достаём токен
TOKEN=$(curl -s -X POST $B/api/auth/register \
  -H 'Content-Type: application/json' \
  -d '{"email":"user@example.com","name":"Хаким","password":"secret123"}' \
  | python3 -c "import sys,json;print(json.load(sys.stdin)['access_token'])")

# создать задачу
curl -X POST $B/api/tasks -H "Authorization: Bearer $TOKEN" \
  -H 'Content-Type: application/json' \
  -d '{"title":"Купить молоко","description":"2 литра"}'

# список своих задач
curl $B/api/tasks -H "Authorization: Bearer $TOKEN"

# отметить выполненной
curl -X PATCH $B/api/tasks/<id> -H "Authorization: Bearer $TOKEN" \
  -H 'Content-Type: application/json' -d '{"done":true}'

# выйти (токен перестанет работать)
curl -X POST $B/api/auth/logout -H "Authorization: Bearer $TOKEN"

# удалить аккаунт
curl -X DELETE $B/api/users/me -H "Authorization: Bearer $TOKEN"

# ближайшие водители (прокси к Яндекс.Такси, без авторизации)
curl "$B/api/drivers/nearest?lon=37.588144&lat=55.733842&classes=econom"
```

### Прокси к Яндекс.Такси

`GET /api/drivers/nearest?lon=<lon>&lat=<lat>&classes=econom,business`

Бэкенд формирует POST к
`https://ya-authproxy.taxi.yandex.ru/integration/turboapp/v1/nearestdrivers`
с телом как у реального клиента Turbo App:
`{"id":<uuid>,"point":[lon,lat],"classes":[...],"current_drivers":[],"is_retro":false,"simplify":true}`
и отдаёт типизированный ответ: список водителей с тарифом, флагом `free` и треком
позиций (`lon/lat/direction/speed/timestamp`).

Параметры: `classes` опционально (по умолчанию `start` — базовый тариф в UZ),
`simplify` опционально (по умолчанию `true` — Яндекс отдаёт упрощённый трек).

### Прайс по тарифам (routestats)

`POST /api/routestats` — тело `{ "route": [[lon,lat], [lon,lat]] }` (2–5 точек).

```sh
curl -X POST "$B/api/routestats" -H 'Content-Type: application/json' \
  -d '{"route":[[69.327258,41.327032],[69.272919,41.283741]]}'
```

Отдаёт упрощённый прайс-лист:
```json
{ "currency":"сум","currency_code":"UZS","distance":"8,1 км","time":"13 мин",
  "offer":"...","tariffs":[{"class":"start","name":"Старт","price":24000,
  "price_text":"24000 сум","waiting":"3 мин","waiting_seconds":180}, ...] }
```
`?raw=true` — вернуть полный ответ Яндекса.

**Авторизация:** в отличие от `nearestdrivers`, боевой эндпоинт
`https://ya-authproxy.taxi.yandex.ru/3.0/routestats` требует креды залогиненного
аккаунта. В `.env` (НЕ в git) нужны только:
- `YANDEX_COOKIE` — заголовок `cookie` целиком (с `Session_id`)
- `YANDEX_USERID` — `x-yataxi-userid`
- `YANDEX_PHONE_ID` — `x-personal-phone-id` (опц.)

**CSRF-токен обновляется автоматически.** Сервер сам берёт свежий `x-csrf-token`
через `POST /csrf_token` (по cookie), кэширует его (TTL ~3600с, с запасом 60с) и
при `401` обновляет и повторяет запрос один раз. Руками `x-csrf-token` ставить не
нужно.

Что обновлять руками: только `YANDEX_COOKIE`, когда истечёт `Session_id`
(разлогин / долгий простой). Тогда `csrf_token` начнёт отдавать 401 — в ошибке
будет подсказка обновить cookie. Как добыть: DevTools → Network → любой запрос к
`ya-authproxy.taxi.yandex.ru` (200) → Copy as cURL → взять `cookie`.

### Подсказки адресов (suggest)

`GET /api/suggest?lon=<lon>&lat=<lat>&part=<текст>&type=a`

- `part` пустой → **zerosuggest**: попап при фокусе (недавние / сохранённые
  «Дом»/«Работа» / рекомендованные места)
- `part` задан → **suggest**: подсказки при наборе текста
- `type`: `a` = откуда (pickup), `b` = куда (destination). По умолчанию `a`
- `?raw=true` — полный ответ Яндекса

Отдаёт упрощённый список:
```json
{ "results": [
  { "title":"улица Мирзо Улугбека, 58","subtitle":"Ташкент","text":"...",
    "short_text":"...","position":[69.327,41.327],"kind":"address",
    "city":"Ташкент","street":"улица Мирзо Улугбека","house":"58","uri":"ymapsbm1://..." }
]}
```

Использует те же креды и авто-CSRF, что и routestats. Эндпоинты Яндекса:
`4.0/persuggest/v1/zerosuggest` и `.../suggest`.

### Заказ такси (order)

Полный цикл, прокси к Яндекс `external/3.0/*` + `3.0/taxiontheway`.

```sh
# 1) ЧЕРНОВИК (машину НЕ вызывает) — безопасно, отдаёт offer/orderid
curl -X POST "$B/api/order" -H 'Content-Type: application/json' -d '{
  "route":[
    {"point":[69.327258,41.327032],"fullname":"Ташкент, улица Мирзо Улугбека, 58"},
    {"point":[69.272919,41.283741],"fullname":"Ташкент, 8-й проезд Мироншаха, 72"}
  ],
  "class":"start","payment_type":"cash"
}'

# 2) РЕАЛЬНЫЙ заказ (выезжает водитель, реальные деньги!) — только с confirm
curl -X POST "$B/api/order?confirm=true" -H 'Content-Type: application/json' -d '{...тот же body...}'

# 3) статус (опрашивать каждые 2-3 сек, пока активен)
curl "$B/api/order/<orderid>"

# 4) отмена
curl -X POST "$B/api/order/<orderid>/cancel"
```

Поток: `routestats(offer)` → `orderdraft` → `ordercommit` (только при `confirm=true`)
→ опрос `taxiontheway` → `cancel`.

**⚠️ Безопасность:** `POST /api/order` по умолчанию делает только **черновик**
(`orderdraft`) — машина не вызывается. Реальный заказ (`ordercommit`) — только при
`?confirm=true`. Отмена после назначения водителя может повлечь штраф; повторные
заказ/отмена — риск бана аккаунта.

**Статус заказа** (`GET /api/order/{id}`) отдаёт `status`
(`search`/`driving`/`waiting`/`transporting`/`complete`/`cancelled`), данные
водителя/машины и ETA (как только водитель принял). `?raw=true` — полный ответ.

**Отмена** = тот же `taxiontheway`, но с `"break":"user"` (отдельного
`cancelorder` у Яндекса нет — подтверждено реальным запросом).

> ПРИМЕЧАНИЕ: тела `orderdraft`/`ordercommit` собраны по известной структуре API
> и требуют боевой проверки. Если Яндекс вернёт ошибку про недостающее поле —
> поправить тело в `src/order.rs` (Яндекс сообщает имя поля). Тела `taxiontheway`
> (статус) и отмены подтверждены реальными запросами.

### Как устроена авторизация

- Пароли хранятся только как **argon2**-хэш.
- При входе/регистрации выдаётся **JWT** (HS256, живёт 24ч), секрет — `JWT_SECRET` из `.env`.
- **Логаут** заносит `jti` токена в таблицу `revoked_tokens` — токен сразу становится невалидным.
- Смена пароля делает старый пароль нерабочим; удаление аккаунта каскадом сносит его задачи
  и любой его токен перестаёт проходить (пользователя больше нет).

## Структура

```
src/
  main.rs      — точка входа, роутер, OpenAPI/Swagger, security scheme, пул БД
  models.rs    — Task / User + DTO (Register/Login/Auth/Update)
  handlers.rs  — CRUD задач (scoped по пользователю)
  users.rs     — register / login / logout / me / update / delete
  drivers.rs   — прокси GET /api/drivers/nearest → Яндекс.Такси (reqwest)
  auth.rs      — JWT, argon2, extractor AuthUser (+ проверка denylist)
  error.rs     — AppError → JSON-ответ с кодом
migrations/
  0001_init.sql   — tasks
  0002_auth.sql   — users, revoked_tokens, tasks.user_id
```

## Как расширять

Новая сущность = новый файл-модель + хендлеры + регистрация роутов в `main.rs`
и добавление путей/схем в `#[openapi(...)]`. Swagger обновится сам.
Чтобы защитить роут — добавь параметр `user: AuthUser` в хендлер
и `security(("bearer_auth" = []))` в его `#[utoipa::path]`.
