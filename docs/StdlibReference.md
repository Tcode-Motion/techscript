# TechScript Standard Library Reference

Generated directly from `StdlibRegistry::new()`.

## `std.ai` (Stub)

**Exports:** `generate_text(arity=3)`

## `std.async` (Beta)

**Exports:** `spawn_async(arity=1)`

## `std.audio` (Stub)

## `std.barcode` (Stub)

## `std.base64` (Stable)

**Exports:** `base64_decode(arity=1)`, `base64_encode(arity=1)`, `from_base64(arity=1)`, `hex_decode(arity=1)`, `hex_encode(arity=1)`, `to_base64(arity=1)`

## `std.benchmark` (Stable)

**Exports:** `run(arity=1)`, `time(arity=1)`

## `std.binary` (Stub)

## `std.cache` (Beta)

**Exports:** `clear(arity=0)`, `get(arity=1)`, `remove(arity=1)`, `set(arity=2)`, `set_ttl(arity=3)`

## `std.canvas` (Beta)

**Exports:** `append(arity=1)`, `background(arity=1)`, `circle(arity=4)`, `close(arity=0)`, `content(arity=0)`, `create(arity=2)`, `line(arity=5)`, `polygon(arity=2)`, `rect(arity=5)`, `render_blocks(arity=0)`, `render_dsl(arity=1)`, `reset(arity=0)`, `save(arity=1)`, `size(arity=2)`, `stroke(arity=4)`, `text(arity=3)`

## `std.channel` (Stable)

**Exports:** `make_channel(arity=0)`, `recv_channel(arity=1)`, `send_channel(arity=2)`

## `std.charts` (Stub)

## `std.collections` (Stable)

**Exports:** `clear(arity=1)`, `contains(arity=2)`, `insert(arity=3)`, `keys(arity=1)`, `length(arity=1)`, `pop(arity=1)`, `push(arity=2)`, `remove(arity=2)`, `reverse(arity=1)`, `sort(arity=1)`, `values(arity=1)`

## `std.compress` (Beta)

**Exports:** `gunzip(arity=2)`, `gzip(arity=2)`, `tar(arity=2)`, `untar(arity=2)`, `unzip(arity=2)`, `zip(arity=2)`

## `std.config` (Stub)

**Exports:** `load(arity=1)`

## `std.crypto` (Beta)

**Exports:** `aes_decrypt(arity=2)`, `aes_encrypt(arity=2)`, `bcrypt_hash(arity=2)`, `bcrypt_verify(arity=2)`, `crc32(arity=1)`, `md5(arity=1)`, `sha1(arity=1)`, `sha256(arity=1)`

## `std.csv` (Stable)

**Exports:** `decode(arity=1)`, `encode(arity=1)`, `parse(arity=1)`, `stringify(arity=1)`

## `std.database` (Beta)

**Exports:** `close(arity=1)`, `connect(arity=1)`, `execute(arity=2)`, `query(arity=2)`

## `std.datetime` (Stable)

**Exports:** `epoch(arity=0)`, `format(arity=2)`, `now(arity=0)`, `unix(arity=0)`

## `std.debug` (Stub)

**Exports:** `inspect(arity=1)`, `trace(arity=0)`

## `std.dns` (Stub)

**Exports:** `lookup(arity=1)`

## `std.docs` (Stub)

## `std.email` (Stub)

**Exports:** `send(arity=3)`

## `std.encoding` (Stable)

**Exports:** `base64_decode(arity=1)`, `base64_encode(arity=1)`, `from_base64(arity=1)`, `hex_decode(arity=1)`, `hex_encode(arity=1)`, `to_base64(arity=1)`

## `std.env` (Stable)

**Exports:** `all(arity=0)`, `args(arity=0)`, `current_dir(arity=0)`, `get(arity=1)`, `set(arity=2)`

## `std.excel` (Stub)

## `std.file` (Stable)

**Exports:** `copy(arity=2)`, `exists(arity=1)`, `read(arity=1)`, `remove(arity=1)`, `write(arity=2)`

## `std.fs` (Stable)

**Exports:** `exists(arity=1)`, `read(arity=1)`, `read_file(arity=1)`, `write(arity=2)`, `write_file(arity=2)`

## `std.ftp` (Stub)

**Exports:** `connect(arity=2)`

## `std.future` (Stable)

**Exports:** `make_future(arity=0)`

## `std.graphics` (Beta)

**Exports:** `create_canvas(arity=2)`, `draw_circle(arity=5)`, `draw_line(arity=6)`, `draw_rect(arity=6)`, `save_jpeg(arity=2)`, `save_png(arity=2)`

## `std.gui` (Stub)

**Exports:** `alert(arity=1)`

## `std.hash` (Stable)

**Exports:** `crc32(arity=1)`, `md5(arity=1)`, `sha1(arity=1)`, `sha256(arity=1)`

## `std.hex` (Stable)

**Exports:** `base64_decode(arity=1)`, `base64_encode(arity=1)`, `from_base64(arity=1)`, `hex_decode(arity=1)`, `hex_encode(arity=1)`, `to_base64(arity=1)`

## `std.http` (Beta)

**Exports:** `get(arity=1)`, `listen(arity=2)`, `post(arity=2)`

## `std.image` (Beta)

**Exports:** `grayscale(arity=1)`, `open(arity=1)`, `resize(arity=3)`

## `std.ini` (Beta)

**Exports:** `parse(arity=1)`

## `std.io` (Stable)

**Exports:** `print(arity=0)`, `println(arity=0)`, `read_line(arity=0)`, `readline(arity=0)`

## `std.json` (Stable)

**Exports:** `decode(arity=1)`, `encode(arity=1)`, `parse(arity=1)`, `stringify(arity=1)`

## `std.jwt` (Beta)

**Exports:** `decode(arity=2)`, `encode(arity=2)`

## `std.localization` (Stub)

## `std.logging` (Stable)

**Exports:** `debug(arity=1)`, `error(arity=1)`, `info(arity=1)`, `warn(arity=1)`

## `std.math` (Stable)

**Constants:** `e`, `pi`

**Exports:** `abs(arity=1)`, `ceil(arity=1)`, `cos(arity=1)`, `exp(arity=1)`, `floor(arity=1)`, `log(arity=1)`, `max(arity=2)`, `min(arity=2)`, `pow(arity=2)`, `random(arity=0)`, `round(arity=1)`, `sin(arity=1)`, `sqrt(arity=1)`, `tan(arity=1)`, `to_float(arity=1)`

## `std.mock` (Stub)

**Exports:** `fn(arity=1)`

## `std.mongodb` (Stub)

**Exports:** `connect(arity=1)`

## `std.mysql` (Stub)

**Exports:** `connect(arity=1)`

## `std.net` (Beta)

**Exports:** `tcp_connect(arity=2)`, `tcp_listen(arity=1)`, `tcp_recv(arity=1)`, `tcp_send(arity=2)`

## `std.notification` (Stub)

**Exports:** `alert(arity=1)`, `show(arity=2)`

## `std.oauth` (Stub)

**Exports:** `authorize(arity=1)`

## `std.os` (Stable)

**Exports:** `hostname(arity=0)`, `name(arity=0)`, `version(arity=0)`

## `std.parallel` (Beta)

**Exports:** `num_cpus(arity=0)`, `run(arity=1)`, `sleep(arity=1)`

## `std.path` (Stable)

**Exports:** `basename(arity=1)`, `extname(arity=1)`, `join(arity=2)`

## `std.pdf` (Stub)

## `std.postgres` (Stub)

**Exports:** `connect(arity=1)`

## `std.powerpoint` (Stub)

## `std.process` (Stable)

**Exports:** `exit(arity=1)`, `pid(arity=0)`, `run(arity=2)`, `spawn(arity=1)`

## `std.profiler` (Stub)

## `std.qrcode` (Stub)

## `std.random` (Stable)

**Exports:** `choice(arity=1)`, `float(arity=2)`, `int(arity=2)`, `randint(arity=2)`, `random(arity=0)`, `range(arity=2)`

## `std.redis` (Beta)

**Exports:** `connect(arity=1)`

## `std.regex` (Stable)

**Exports:** `captures(arity=2)`, `find(arity=2)`, `find_all(arity=2)`, `full_match(arity=2)`, `matches(arity=2)`, `replace(arity=3)`

## `std.report` (Stub)

## `std.scheduler` (Stub)

**Exports:** `delay(arity=2)`, `interval(arity=2)`, `sleep(arity=1)`

## `std.security` (Stub)

**Exports:** `hash(arity=1)`, `random_bytes(arity=1)`, `random_int(arity=2)`

## `std.settings` (Stub)

## `std.socket` (Beta)

**Exports:** `connect(arity=2)`, `listen(arity=1)`

## `std.sqlite` (Beta)

**Exports:** `close(arity=1)`, `execute(arity=2)`, `open(arity=1)`, `query(arity=2)`

## `std.string` (Stable)

**Exports:** `contains(arity=2)`, `from_bool(arity=1)`, `from_float(arity=1)`, `from_int(arity=1)`, `join(arity=2)`, `replace(arity=3)`, `split(arity=2)`, `to_lower(arity=1)`, `to_upper(arity=1)`, `trim(arity=1)`

## `std.strings` (Stable)

**Exports:** `contains(arity=2)`, `from_bool(arity=1)`, `from_float(arity=1)`, `from_int(arity=1)`, `join(arity=2)`, `replace(arity=3)`, `split(arity=2)`, `to_lower(arity=1)`, `to_upper(arity=1)`, `trim(arity=1)`

## `std.svg` (Stub)

## `std.sync` (Beta)

**Exports:** `make_mutex(arity=0)`, `mutex_lock(arity=1)`, `mutex_unlock(arity=1)`, `shared(arity=1)`, `shared_add(arity=2)`, `shared_get(arity=1)`, `shared_set(arity=2)`

## `std.sys` (Stable)

**Exports:** `arch(arity=0)`, `cpucount(arity=0)`, `disk(arity=0)`, `memory(arity=0)`, `os(arity=0)`

## `std.system` (Stable)

**Exports:** `arch(arity=0)`, `cpucount(arity=0)`, `disk(arity=0)`, `memory(arity=0)`, `name(arity=0)`, `os(arity=0)`

## `std.task` (Stub)

## `std.terminal` (Stub)

**Exports:** `clear(arity=0)`, `color(arity=1)`, `read(arity=0)`

## `std.testing` (Stable)

**Exports:** `assert(arity=2)`, `assert_eq(arity=3)`, `assert_ne(arity=3)`, `benchmark(arity=2)`, `mock_fn(arity=1)`, `mock_object(arity=1)`

## `std.theme` (Stub)

## `std.thread` (Beta)

**Exports:** `join(arity=1)`, `spawn(arity=1)`

## `std.time` (Stable)

**Exports:** `format(arity=1)`, `now(arity=0)`, `sleep(arity=1)`

## `std.toml` (Beta)

**Exports:** `parse(arity=1)`, `stringify(arity=1)`

## `std.url` (Beta)

**Exports:** `url_parse(arity=1)`

## `std.uuid` (Stable)

**Exports:** `uuid_v4(arity=0)`, `v4(arity=0)`

## `std.video` (Stub)

## `std.web` (Beta)

**Exports:** `fetch(arity=1)`, `page(arity=2)`, `render_dsl(arity=1)`, `render_html(arity=0)`, `serve(arity=1)`, `set_content(arity=1)`, `start(arity=2)`, `start_website(arity=0)`, `stop(arity=0)`, `web_api_send(arity=2)`, `web_start_website(arity=0)`

## `std.websocket` (Stub)

**Exports:** `connect(arity=1)`

## `std.word` (Stub)

## `std.xml` (Beta)

**Exports:** `parse(arity=1)`, `stringify(arity=1)`

## `std.yaml` (Beta)

**Exports:** `parse(arity=1)`, `stringify(arity=1)`

