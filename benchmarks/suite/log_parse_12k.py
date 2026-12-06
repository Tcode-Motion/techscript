errors = 0
total_ms = 0
i = 0
while i < 12000:
    code = i % 5
    if code == 0:
        line = "ERROR|api|500|31"
    elif code == 1:
        line = "WARN|db|429|18"
    else:
        line = "INFO|web|200|4"
    parts = line.split("|")
    if parts[0] == "ERROR":
        errors += 1
    total_ms += int(parts[3])
    i += 1

print(f"errors={errors} total_ms={total_ms}")
