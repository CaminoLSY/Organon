# Computer science: beyond learning and control

Use for algorithms, complexity, systems, programming languages, security, and
human–computer interaction. Learning and control operations have their own
[reference](algorithm-inspiration.md).

| Move | Question |
| --- | --- |
| Beyond worst case | Which instance structure makes practice differ from worst-case analysis? |
| Reduction | Can a mapping import a construction, algorithm, equivalence, or lower bound? |
| Impossibility | Which model assumption creates the obstruction, and what changes if it is relaxed? |
| Frontier | What trade-off links space, time, consistency, availability, privacy, or communication? |
| Computation model | Would approximation, randomization, streaming, online input, or amortization change the question? |
| Parameterized structure | Can the hard part be confined to a meaningful structural parameter? |
| Cost model | Does hardware or deployment change which operation dominates? |
| Locality | Could layout, scheduling, or reuse make an expensive operation rare? |
| Tail | Does fan-out or aggregation make rare slow cases dominate the system? |
| Ordering | Which causal or consistency relations does the application actually need? |
| Construction and specification | Could types, contracts, or proof objects make the required property checkable during construction? |
| Adversary | What changes with adaptive inputs, side channels, or different access? |
| Practice | Which user workaround exposes a missing capability or an inadequate abstraction? |
| Responsibility | Where does a guarantee fail, and which layer has enough context to check the final property? |
| Indirection | Can decoupling logical names, times, or interfaces from physical representation enable migration, isolation, or lazy evaluation? |
| Speculation and rollback | Can slow dependency checks be replaced by optimistic execution with a cheap conflict detector and bounded rollback? |
| Static versus dynamic split | Which runtime check or search can be hoisted into compilation, type structure, or ahead-of-time specialization? |

## Turn a theorem's boundary into questions

FLP considers deterministic consensus in a fully asynchronous message-passing
model with possible crash failure. Even with reliable delivery under its
admissibility conditions, termination cannot be guaranteed in every admissible
execution. It does not say that every execution fails.
[Original paper, model and impossibility result](https://groups.csail.mit.edu/tds/papers/Lynch/jacm85.pdf).

Branches can change timing assumptions, failure information, randomization, or the
required guarantee. Name the changed model; success in it does not refute FLP.

A second source is smoothed analysis: Spielman and Teng analyze a particular
two-phase shadow-vertex simplex algorithm under a specified perturbation model.
This is not a polynomial-time guarantee for every pivot rule or every input.
[Original paper](https://arxiv.org/abs/cs/0111050).
The generative question is which model of instances explains a practical success,
and what observations would distinguish that account from a convenient assumption.

## Put checks where their meaning is available

Saltzer, Reed, and Clark's file-transfer example distinguishes an end-to-end
correctness check from useful lower-layer reliability measures.
[Original paper, file transfer and performance discussion](https://web.mit.edu/Saltzer/www/publications/endtoend/endtoend.pdf).

A transfer may concern interfaces, proof-carrying outputs, recovery granularity,
or the relation between local and final guarantees. Moving checks has information
and performance consequences; lower layers can still contribute.

For practical solver success, alternative questions include instance structure,
the cost model, heuristic interaction, and benchmark selection. Preserve the
specified computational model when applying reductions or proof-system lower
bounds; changing solver capabilities can change which bound applies.
