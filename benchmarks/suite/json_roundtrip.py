import json
data = {"name": "TechScript", "version": 230, "tags": ["fast", "safe", "clean"]}
i = 0
last_len = 0
while i < 1000:
    raw = json.dumps(data)
    parsed = json.loads(raw)
    last_len = len(parsed["tags"])
    i += 1
print(last_len)
