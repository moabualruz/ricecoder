//! A factory may resolve other services from the container it is called with.

use std::{sync::Arc, time::Duration};

use ricecoder_di::DIContainer;

struct Leaf(u32);
struct Branch(Arc<Leaf>);
struct Root {
    branch: Arc<Branch>,
    leaf: Arc<Leaf>,
}

fn container() -> DIContainer {
    let c = DIContainer::new();
    c.register(|_| Ok(Arc::new(Leaf(7)))).unwrap();
    c.register(|c| Ok(Arc::new(Branch(c.resolve::<Leaf>()?))))
        .unwrap();
    c.register(|c| {
        Ok(Arc::new(Root {
            branch: c.resolve::<Branch>()?,
            leaf: c.resolve::<Leaf>()?,
        }))
    })
    .unwrap();
    c
}

fn within_timeout<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.recv_timeout(Duration::from_secs(5))
        .expect("resolve deadlocked on a nested dependency")
}

#[test]
fn nested_singletons_resolve_and_share_instances() {
    let (leaf_value, same_leaf, same_root) = within_timeout(|| {
        let c = container();
        let root = c.resolve::<Root>().unwrap();
        let again = c.resolve::<Root>().unwrap();
        (
            root.branch.0 .0,
            Arc::ptr_eq(&root.leaf, &root.branch.0),
            Arc::ptr_eq(&root, &again),
        )
    });
    assert_eq!(leaf_value, 7);
    assert!(same_leaf, "singleton dependency must be shared");
    assert!(same_root);
}

#[test]
fn nested_transients_create_fresh_instances() {
    let distinct = within_timeout(|| {
        let c = DIContainer::new();
        c.register(|_| Ok(Arc::new(Leaf(1)))).unwrap();
        c.register_transient(|c| Ok(Arc::new(Branch(c.resolve::<Leaf>()?))))
            .unwrap();
        let a = c.resolve::<Branch>().unwrap();
        let b = c.resolve::<Branch>().unwrap();
        !Arc::ptr_eq(&a, &b) && Arc::ptr_eq(&a.0, &b.0)
    });
    assert!(distinct);
}
