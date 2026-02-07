We can represent unification as merging DAGs, since `Term`s themselves are already DAGs.

A term like `f(g(X), h(X, a))` is a tree only if you duplicate `X`. The moment you acknowledge sharing, it's a DAG

So unification is essentially merging these DAGs into a single consistent structure.

Things we get for free in this representation:

- Topological sort order = optimal order of applying substitutions on terms. Every substitution is applied at most once, just like in WAM
- Cycle detection in the substitution DAG = occurs check. Topo sort succeeds only if there are no cycles, and a cycle in the substitution DAG means

    ```X → ... → X```, i.e. X depends on itself, which is the occurs check.

    However, we use reachability bit vectors for detecting cycles in the substitution DAG, more about that later.
- DAG of goals reveals the amount of independent subgoals, dependent subgoals, search complexity, e.g.
    ```
    ?- p(X, Y), q(Y, Z), r(Z, X).

        p --- X --- r
        |         |
        Y         Z
        |         |
        q --------+
    ```
    components disconnected = independent subgoals

    connected = reveals dependency order

    tree width of this graph = measurement of search complexity

- `Term` DAG reveals available parallelism. Since we have a dependency graph, we can identify clusters that can be run completely independently. And the longest chain represents the minimum # of steps one thread/unit of execution must perform.


Then we can add bit representation to terms in order to speed up some operations.

For examle, you constantly need to answer questions like:
- Is this node a variable?
- Can X reach Y?
- Does variable V appear inside term T?

You don't want to traverse the graph for each query, so you partition the graph into 64 bit ints, each integer represents 64 nodes and can answer questions in bulk if we utilize bit masks.

```
node:       5  4  3  2  1  0
---
mask:       0  0  0  0  1  0  =  0b000010  (only node 1 is a variable... err, "X")
---
                0  1  0  0  0  0  =  0b010000  (node 4 is also a variable... "Y")
---
result:      0  1  0  0  1  0  =  0b010010  ← "which nodes are variables?"
```

On top of that, for each node, you build a number that answers "who can I eventually reach?"

```
        f(0)
       / \
     X(1) g(2)
          |
         a(3)

reach[3] = 0000   (a is a leaf, reaches nobody)
reach[2] = 1000   (g reaches node 3)
reach[1] = 0000   (X is a leaf)
reach[0] = 0110   (f reaches nodes 1 and 2)
         → but also everything THEY reach:
reach[0] = 0110 | reach[1] | reach[2]
         = 0110 | 0000 | 1000
         = 1110   (f can reach nodes 1, 2, and 3)
```
You compute this once, bottom-up, in topological order O(N^2/64). After that, every reachability question is O(N/64). We can further take advantage of it by using SIMD, e.g. with `FixedBitSet`

So the full algo looks something like this:

```
unify(root_a, root_b):
    // first build combined DAG, compute reachability via topo sort
	order = topo_sort(dag)          // leaves first
    for node in order:              // leaves -> roots
        reach[node] = direct_children_mask(node)
        for child in children[node]:
            reach[node] |= reach[child]

    // also compute reverse reachability (who can reach me?)
    for node in reverse(order):     // roots -> leaves
        for child in children[node]:
            ancestors[child] |= (1 << node) | ancestors[node]

    queue = [(root_a, root_b)]      // can use a stack too
    parent_of = {}                  // binding map (union-find)

    while queue not empty:
        (a, b) = queue.pop()
        a, b = find(a), find(b)
        if a == b: continue

        if (var_mask >> a) & 1:            // a is variable
            if (reach[b] >> a) & 1: FAIL   // occurs check: 1 bit op
            bind(a → b)
            propagate_reach(a, b)          // update ancestors' reachability
        elif (var_mask >> b) & 1:          // b is variable
            if (reach[a] >> b) & 1: FAIL
            bind(b → a)
            propagate_reach(b, a)
        elif functor[a] == functor[b] and arity[a] == arity[b]:
            for i in 0..arity[a]:
                queue.push((children[a][i], children[b][i]))
        else:
            FAIL

    return bindings

propagate_reach(var, term):
    // everyone who can reach var can now also reach everything term reaches
    affected = ancestors[var]              // one bit vector lookup
    while affected != 0:
        node = lowest_set_bit(affected)
        affected &= affected - 1          // clear lowest bit
        reach[node] |= reach[term] | (1 << term)
```

It is far from optimal, but reveals some interesting emerging properties