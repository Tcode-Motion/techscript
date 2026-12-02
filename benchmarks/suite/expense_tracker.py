entries = []
i = 0
while i < 1000:
    entries.append({"cat": "food", "amt": i % 50})
    i += 1
total = 0
for e in entries:
    total += e["amt"]
print(total)
