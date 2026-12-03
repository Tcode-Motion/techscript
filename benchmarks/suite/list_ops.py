xs = []
i = 0
while i < 10000:
    xs.append(i)
    i += 1
total = 0
for x in xs:
    total += x
print(total)
