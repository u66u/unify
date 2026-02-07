use std::collections::{HashMap, VecDeque};
use std::time::Instant;

#[derive(Clone)]
enum Term {
    Var(u32),
    Const(u32),
    Comp { functor: u32, children: Vec<Term> },
}

#[derive(Clone, Copy)]
enum NodeKind {
    Var,
    Const(u32),
    Comp {
        functor: u32,
        arity: u16,
        child_offset: usize,
    },
}

#[derive(Clone)]
struct Bits {
    words: Vec<u64>,
}
impl Bits {
    fn new(bit_count: usize) -> Self {
        Self {
            words: vec![0; bit_count.div_ceil(64)],
        }
    }
    fn set(&mut self, bit: usize) {
        self.words[bit / 64] |= 1u64 << (bit % 64);
    }
    fn test(&self, bit: usize) -> bool {
        (self.words[bit / 64] >> (bit % 64)) & 1 == 1
    }
    fn or_assign(&mut self, other: &Bits) {
        for i in 0..self.words.len() {
            self.words[i] |= other.words[i];
        }
    }
    fn take_lsb(&mut self) -> Option<usize> {
        for word_idx in 0..self.words.len() {
            let word = self.words[word_idx];
            if word != 0 {
                let bit = word.trailing_zeros() as usize;
                self.words[word_idx] &= word - 1;
                return Some(word_idx * 64 + bit);
            }
        }
        None
    }
}

struct TempNode {
    kind: NodeKind,
    children: Vec<usize>,
}

struct FlatDag {
    kinds: Vec<NodeKind>,
    children: Vec<usize>,
    var_mask: Bits,
    const_mask: Bits,
    comp_mask: Bits,
    ancestors: Vec<Bits>,
    initial_reach: Vec<Bits>,
}
impl FlatDag {
    fn child(&self, node: usize, idx: usize) -> usize {
        if let NodeKind::Comp { child_offset, .. } = self.kinds[node] {
            self.children[child_offset + idx]
        } else {
            0
        }
    }
}

struct Builder {
    nodes: Vec<TempNode>,
    variables: HashMap<u32, usize>,
}
impl Builder {
    fn new() -> Self {
        Self {
            nodes: vec![],
            variables: HashMap::new(),
        }
    }
    #[inline]
    fn push_const(&mut self, symbol: u32) -> usize {
        let id = self.nodes.len();
        self.nodes.push(TempNode {
            kind: NodeKind::Const(symbol),
            children: vec![],
        });
        id
    }
    fn intern(&mut self, term: &Term) -> usize {
        match term {
            Term::Var(v) => {
                if let Some(&id) = self.variables.get(v) {
                    id
                } else {
                    let id = self.nodes.len();
                    self.nodes.push(TempNode {
                        kind: NodeKind::Var,
                        children: vec![],
                    });
                    self.variables.insert(*v, id);
                    id
                }
            }
            Term::Const(symbol) => self.push_const(*symbol),
            Term::Comp { functor, children } => {
                let mut child_ids = Vec::with_capacity(children.len());
                for child in children {
                    child_ids.push(self.intern(child));
                }
                let id = self.nodes.len();
                self.nodes.push(TempNode {
                    kind: NodeKind::Comp {
                        functor: *functor,
                        arity: children.len() as u16,
                        child_offset: 0,
                    },
                    children: child_ids,
                });
                id
            }
        }
    }
    fn finish(self) -> FlatDag {
        let node_count = self.nodes.len();
        let mut kinds = vec![NodeKind::Var; node_count];
        let mut flat_children = vec![];
        let mut parents = vec![Vec::<usize>::new(); node_count];
        let mut unresolved_children = vec![0usize; node_count];

        for node in 0..node_count {
            unresolved_children[node] = self.nodes[node].children.len();
            for &child in &self.nodes[node].children {
                parents[child].push(node);
            }
        }

        for node in 0..node_count {
            kinds[node] = match self.nodes[node].kind {
                NodeKind::Comp { functor, arity, .. } => {
                    let offset = flat_children.len();
                    for &child in &self.nodes[node].children {
                        flat_children.push(child);
                    }
                    NodeKind::Comp {
                        functor,
                        arity,
                        child_offset: offset,
                    }
                }
                other => other,
            };
        }

        let mut order = Vec::with_capacity(node_count);
        let mut queue = VecDeque::new();
        for node in 0..node_count {
            if unresolved_children[node] == 0 {
                queue.push_back(node);
            }
        }
        while let Some(node) = queue.pop_front() {
            order.push(node);
            for &parent in &parents[node] {
                unresolved_children[parent] -= 1;
                if unresolved_children[parent] == 0 {
                    queue.push_back(parent);
                }
            }
        }
        debug_assert_eq!(order.len(), node_count, "cycle detected!");

        let mut var_mask = Bits::new(node_count);
        let mut const_mask = Bits::new(node_count);
        let mut comp_mask = Bits::new(node_count);
        for node in 0..node_count {
            match kinds[node] {
                NodeKind::Var => var_mask.set(node),
                NodeKind::Const(_) => const_mask.set(node),
                NodeKind::Comp { .. } => comp_mask.set(node),
            }
        }

        let mut reach = vec![Bits::new(node_count); node_count];
        for &node in &order {
            if let NodeKind::Comp {
                arity,
                child_offset,
                ..
            } = kinds[node]
            {
                for idx in 0..arity as usize {
                    let child = flat_children[child_offset + idx];
                    reach[node].set(child);
                    let child_reach = reach[child].clone();
                    reach[node].or_assign(&child_reach);
                }
            }
        }

        let mut ancestors = vec![Bits::new(node_count); node_count];
        for &node in order.iter().rev() {
            if let NodeKind::Comp {
                arity,
                child_offset,
                ..
            } = kinds[node]
            {
                for idx in 0..arity as usize {
                    let child = flat_children[child_offset + idx];
                    let ancestor_of_node = ancestors[node].clone();
                    ancestors[child].or_assign(&ancestor_of_node);
                    ancestors[child].set(node);
                }
            }
        }

        FlatDag {
            kinds,
            children: flat_children,
            var_mask,
            const_mask,
            comp_mask,
            ancestors,
            initial_reach: reach,
        }
    }
}

struct BitUnify {
    dag: FlatDag,
    parent_of: Vec<usize>,
    reach: Vec<Bits>,
    ancestors: Vec<Bits>,
}
impl BitUnify {
    fn new(left: &Term, right: &Term) -> (Self, usize, usize) {
        let mut builder = Builder::new();
        let l_root = builder.intern(left);
        let r_root = builder.intern(right);
        let dag = builder.finish();
        let node_count = dag.kinds.len();
        let parent_of = (0..node_count).collect::<Vec<_>>();
        let reach = dag.initial_reach.clone();
        let ancestors = dag.ancestors.clone();

        (
            Self {
                dag,
                parent_of,
                reach,
                ancestors,
            },
            l_root,
            r_root,
        )
    }
    #[inline(always)]
    fn reset(&mut self) {
        for i in 0..self.parent_of.len() {
            self.parent_of[i] = i;
            self.reach[i] = self.dag.initial_reach[i].clone();
            self.ancestors[i] = self.dag.ancestors[i].clone();
        }
    }
    #[inline(always)]
    fn find(&mut self, node: usize) -> usize {
        let mut x = node;
        while self.parent_of[x] != x {
            x = self.parent_of[x];
        }
        let root = x;
        let mut y = node;
        while self.parent_of[y] != y {
            let parent = self.parent_of[y];
            self.parent_of[y] = root;
            y = parent;
        }
        root
    }
    #[inline(always)]
    fn is_var(&self, node: usize) -> bool {
        self.dag.var_mask.test(node)
    }
    #[inline(always)]
    fn propagate_reach(&mut self, variable: usize, term: usize) {
        let mut affected = self.ancestors[variable].clone();
        while let Some(node) = affected.take_lsb() {
            let term_reach = self.reach[term].clone();
            self.reach[node].or_assign(&term_reach);
            self.reach[node].set(term);
        }
    }
    #[inline(always)]
    fn bind(&mut self, variable: usize, term: usize) {
        if self.is_var(term) {
            let var_anc = self.ancestors[variable].clone();
            self.ancestors[term].or_assign(&var_anc);
            self.ancestors[term].set(variable);
        }
        self.parent_of[variable] = term;
        self.propagate_reach(variable, term);
    }
    fn unify(&mut self, l_root: usize, r_root: usize) -> bool {
        self.reset();
        let mut queue = VecDeque::new();
        queue.push_back((l_root, r_root));

        while let Some((left, right)) = queue.pop_front() {
            let a = self.find(left);
            let b = self.find(right);
            if a == b {
                continue;
            }

            let a_const = self.dag.const_mask.test(a);
            let b_const = self.dag.const_mask.test(b);
            let a_compound = self.dag.comp_mask.test(a);
            let b_compound = self.dag.comp_mask.test(b);

            if self.is_var(a) {
                if self.reach[b].test(a) {
                    return false;
                }
                self.bind(a, b);
                continue;
            }
            if self.is_var(b) {
                if self.reach[a].test(b) {
                    return false;
                }
                self.bind(b, a);
                continue;
            }
            if a_const != b_const || a_compound != b_compound {
                return false;
            }

            match (self.dag.kinds[a], self.dag.kinds[b]) {
                (NodeKind::Const(x), NodeKind::Const(y)) if x == y => {}
                (
                    NodeKind::Comp {
                        functor: l_functor,
                        arity: l_arity,
                        ..
                    },
                    NodeKind::Comp {
                        functor: r_functor,
                        arity: r_arity,
                        ..
                    },
                ) if l_functor == r_functor && l_arity == r_arity => {
                    for idx in 0..l_arity as usize {
                        queue.push_back((self.dag.child(a, idx), self.dag.child(b, idx)));
                    }
                }
                _ => return false,
            }
        }
        true
    }
}

// benchmark
fn var(id: u32) -> Term {
    Term::Var(id)
}
fn constant(id: u32) -> Term {
    Term::Const(id)
}
fn compound(functor: u32, children: Vec<Term>) -> Term {
    Term::Comp { functor, children }
}

fn nest(depth: usize, seed: Term, functor: u32, atom: u32) -> Term {
    (0..depth).fold(seed, |term, _| {
        compound(functor, vec![term, constant(atom)])
    })
}

fn bench(name: &str, left: Term, right: Term, loops: usize, expect_success: bool) {
    let (mut unifier, l_root, r_root) = BitUnify::new(&left, &right);
    let mut passes = 0usize;
    let t0 = Instant::now();
    for _ in 0..loops {
        let w = unifier.unify(l_root, r_root);
        if w == expect_success {
            passes += 1;
        }
    }
    let t1 = t0.elapsed().as_secs_f64();
    println!(
        "case={} loops={} passes={} elapsed_s={:.6} per_op_ns={:.2}",
        name,
        loops,
        passes,
        t1,
        t1 * 1e9 / loops as f64
    );
}

fn main() {
    let function_f = 1u32;
    let atom_z = 2u32;
    let depth = 24usize;

    println!("impl=bitdag_unify runtime=rust algorithm=dag+toposort+bitvectors");
    bench(
        "pair_ok",
        compound(function_f, vec![var(0), constant(atom_z)]),
        compound(function_f, vec![constant(atom_z), var(1)]),
        200_000,
        true,
    );
    bench(
        "deep_ok",
        nest(depth, var(0), function_f, atom_z),
        nest(depth, constant(atom_z), function_f, atom_z),
        10_000,
        true,
    );
    bench(
        "occurs_fail",
        var(0),
        nest(depth, var(0), function_f, atom_z),
        10_000,
        false,
    );
}
