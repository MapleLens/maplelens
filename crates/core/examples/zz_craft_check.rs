use maplelens_core::crafting::{Book, journal::Levels, lists};
use maplelens_core::inventory::Empty;
use maplelens_core::market::catalog::Catalog;
use maplelens_core::market::snapshot;
fn main() {
    let path = std::env::args().nth(1).unwrap();
    let bytes = std::fs::read_to_string(path).unwrap();
    let snap = snapshot::parse_snapshot(&bytes).unwrap();
    let catalog = Catalog::new(snap.items, None);
    let book = Book::from_catalog(&catalog);
    println!("{} recipes", book.len());
    for r in lists::most_profitable(&book, &Levels::default(), 8) {
        let p = &r.plan;
        println!(
            "{} profit {:.0} cost {:.0} sale {:.0} steps {:?} buys {:?}",
            p.item,
            p.profit().unwrap(),
            p.cost().unwrap(),
            p.sale().unwrap(),
            p.steps.iter().map(|s| (s.item.clone(), s.crafts)).collect::<Vec<_>>(),
            p.buys.iter().map(|b| (b.item.clone(), b.count, b.each)).collect::<Vec<_>>()
        );
    }
    let p = book.plan("Steel Avarice", 1, &Empty).unwrap();
    println!("{:#?}", p);
}
