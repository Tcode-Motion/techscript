# TechScript Standard Library Reference

The standard library modules provide native, zero-dependency capabilities across common domains.

---

## 1. `math`
High-performance arithmetic and trigonometric operations:
- `math.abs(x)` â€” Absolute value
- `math.sqrt(x)` â€” Square root
- `math.pow(x, exp)` â€” Power
- `math.sin(rad)`, `math.cos(rad)`, `math.tan(rad)` â€” Trigonometry
- `math.floor(x)`, `math.ceil(x)`, `math.round(x)` â€” Rounding
- `math.min(a, b)`, `math.max(a, b)` â€” Extrema

```txs
dist is math.sqrt(math.pow(x2 - x1, 2) + math.pow(y2 - y1, 2))
```

---

## 2. `text`
Unicode-aware string manipulations:
- `text.length(s)` â€” Character length
- `text.upper(s)` â€” Convert to uppercase
- `text.lower(s)` â€” Convert to lowercase
- `text.trim(s)` â€” Strip leading and trailing whitespace
- `text.split(s, delimiter)` â€” Split into array of strings
- `text.join(array, separator)` â€” Join array of strings
- `text.contains(s, substring)` â€” Substring check
- `text.replace(s, target, replacement)` â€” Substring replacement

---

## 3. `collections`
Dynamic arrays and dictionaries:
- `collections.length(col)` â€” Count elements
- `collections.push(arr, item)` â€” Append item to array
- `collections.pop(arr)` â€” Remove and return last element
- `collections.insert(arr, index, item)` â€” Insert at index
- `collections.remove(arr, index)` â€” Remove at index
- `collections.contains(col, item)` â€” Membership check
- `collections.keys(map)` â€” List of dictionary keys
- `collections.values(map)` â€” List of dictionary values

---

## 4. `json`
Serialization and deserialization:
- `json.parse(str)` â€” Parse JSON string into TechScript data structure
- `json.stringify(val)` â€” Encode TechScript data structure into JSON string

```txs
raw_config is files.read("app.json")
config is json.parse(raw_config)
say "Port: {config['port']}"
```

---

## 5. `files`
Safe filesystem operations:
- `files.read(path)` â€” Read entire file to string
- `files.write(path, content)` â€” Overwrite file with content
- `files.append(path, content)` â€” Append content to file
- `files.exists(path)` â€” Check path existence
- `files.remove(path)` â€” Delete file

---

## 6. `http`
Synchronous and asynchronous network requests:
- `http.get(url)` â€” Send HTTP GET request, returns response dictionary with `status`, `body`, and `headers`
- `http.post(url, body)` â€” Send HTTP POST request with payload
- `http.put(url, body)` â€” Send HTTP PUT request
- `http.delete(url)` â€” Send HTTP DELETE request

---

## 7. `time`
Time, timestamps, and delays:
- `time.now()` â€” Current UNIX timestamp in seconds
- `time.now_ms()` â€” Current UNIX timestamp in milliseconds
- `time.sleep_ms(ms)` â€” Sleep current execution thread for milliseconds
