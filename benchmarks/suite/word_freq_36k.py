vocab = ["alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta", "theta", "iota", "kappa", "lambda", "mu"]
counts = {}
total = 0
i = 0
while i < 36000:
    w = vocab[i % 12]
    if w in counts:
        counts[w] = counts[w] + 1
    else:
        counts[w] = 1
    total += 1
    i += 1

print(f"total={total} unique={len(counts)} alpha={counts['alpha']}")
