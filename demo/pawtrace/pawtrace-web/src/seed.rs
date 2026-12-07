//! Seed data: a month of shop history, sent as commands through the runtime and the processes,
//! exactly as the pages send them. Ids and the order mix are fixed; times count back from `now`.

use triad_core::{Aggregate, Ctx};
use triad_http::Shared;
use triad_runtime::Store;

use pawtrace::cart::{AddItem, Cart, CartCommand, CheckOut};
use pawtrace::customer::{AddNote, Customer, CustomerCommand};
use pawtrace::follow_up::{Complete, FollowUp, FollowUpCommand, Schedule};
use pawtrace::order::{Deliver, Order, OrderCommand, Ship};
use pawtrace::product::{List, Product, ProductCommand, Restock};
use pawtrace::purchase_order::{Draft, PurchaseOrder, PurchaseOrderCommand, Receive, Submit};
use pawtrace::shared::{DAY_MS, day_of};
use pawtrace::supplier::{Register, Supplier, SupplierCommand};
use pawtrace::{Category, Delivery};

use crate::driver;

/// A card that is approved.
pub const GOOD_CARD: &str = "4242 4242 4242 4242";
/// A card that is declined.
pub const DECLINED_CARD: &str = "4000 0000 0000 0002";

const HOUR_MS: i64 = 3_600_000;

/// Suppliers: id, name, email, lead time in days.
pub const SUPPLIERS: [(&str, &str, &str, u32); 4] = [
    (
        "sup-northwood",
        "Northwood Pet Supply",
        "orders@northwood.example",
        5,
    ),
    (
        "sup-trailhead",
        "Trailhead Foods",
        "po@trailhead.example",
        7,
    ),
    (
        "sup-bluereef",
        "Blue Reef Aquatics",
        "sales@bluereef.example",
        9,
    ),
    (
        "sup-featherly",
        "Featherly Bird Co.",
        "hello@featherly.example",
        6,
    ),
];

/// A product to list: SKU, name, category, price, reorder point, supplier, opening stock, blurb.
pub struct SeedProduct {
    /// SKU.
    pub sku: &'static str,
    /// Name.
    pub name: &'static str,
    /// Category.
    pub category: Category,
    /// Price in cents.
    pub price_cents: u64,
    /// Reorder point.
    pub reorder_point: u32,
    /// Supplier id.
    pub supplier_id: &'static str,
    /// Units at the start.
    pub opening: u32,
    /// One paragraph.
    pub description: &'static str,
}

#[allow(clippy::too_many_arguments)]
const fn p(
    sku: &'static str,
    name: &'static str,
    category: Category,
    price_cents: u64,
    reorder_point: u32,
    supplier_id: &'static str,
    opening: u32,
    description: &'static str,
) -> SeedProduct {
    SeedProduct {
        sku,
        name,
        category,
        price_cents,
        reorder_point,
        supplier_id,
        opening,
        description,
    }
}

/// The catalog.
pub const PRODUCTS: [SeedProduct; 18] = [
    p(
        "SKU-1042",
        "Trailhead Salmon Kibble, 12 kg",
        Category::Dog,
        6_400,
        10,
        "sup-trailhead",
        60,
        "Wild salmon is the first ingredient, with sweet potato and pumpkin for steady digestion. Grain free, made in small batches in Kelowna.",
    ),
    p(
        "SKU-1043",
        "Trailhead Lamb & Rice Kibble, 6 kg",
        Category::Dog,
        3_800,
        8,
        "sup-trailhead",
        40,
        "Pasture-raised lamb and brown rice for dogs with sensitive stomachs. No corn, wheat or soy.",
    ),
    p(
        "SKU-1101",
        "Rope Tug Toy",
        Category::Dog,
        1_299,
        6,
        "sup-northwood",
        35,
        "Braided cotton rope with two knots. Cleans teeth while you play; machine washable.",
    ),
    p(
        "SKU-1102",
        "Reflective Leash, 1.8 m",
        Category::Dog,
        2_499,
        5,
        "sup-northwood",
        30,
        "Padded handle, reflective stitching and a locking clip for evening walks.",
    ),
    p(
        "SKU-1103",
        "Orthopedic Dog Bed, Large",
        Category::Dog,
        11_900,
        3,
        "sup-northwood",
        9,
        "Memory foam with a washable cover. Supports joints for older and larger dogs.",
    ),
    p(
        "SKU-2010",
        "Feather Wand Teaser",
        Category::Cat,
        1_199,
        6,
        "sup-northwood",
        40,
        "A flexible wand with natural feathers and a bell. Indoor cats chase it for hours.",
    ),
    p(
        "SKU-2011",
        "Salmon Pâté Cat Food, 12 pack",
        Category::Cat,
        2_899,
        8,
        "sup-trailhead",
        45,
        "Smooth pâté with salmon and broth. Twelve 85 g cans.",
    ),
    p(
        "SKU-2012",
        "Clumping Litter, 10 kg",
        Category::Cat,
        2_199,
        8,
        "sup-northwood",
        40,
        "Low dust, unscented clay litter that clumps fast and scoops clean.",
    ),
    p(
        "SKU-2013",
        "Sisal Scratching Post",
        Category::Cat,
        4_499,
        4,
        "sup-northwood",
        7,
        "A 75 cm post wrapped in natural sisal on a heavy base that will not tip.",
    ),
    p(
        "SKU-3001",
        "Tropical Flake Food, 100 g",
        Category::Fish,
        899,
        8,
        "sup-bluereef",
        50,
        "A daily staple for tropical community fish, with spirulina for colour.",
    ),
    p(
        "SKU-3002",
        "Nano Aquarium Filter",
        Category::Fish,
        3_499,
        3,
        "sup-bluereef",
        3,
        "A quiet internal filter for tanks up to 40 litres, with adjustable flow.",
    ),
    p(
        "SKU-3003",
        "Water Conditioner, 500 ml",
        Category::Fish,
        1_399,
        5,
        "sup-bluereef",
        30,
        "Makes tap water safe in seconds: removes chlorine and binds heavy metals.",
    ),
    p(
        "SKU-4001",
        "Finch Seed Mix, 2 kg",
        Category::Bird,
        1_599,
        6,
        "sup-featherly",
        30,
        "Millet, canary grass seed and niger for finches and other small birds.",
    ),
    p(
        "SKU-4002",
        "Cuttlebone, 3 pack",
        Category::Bird,
        599,
        6,
        "sup-featherly",
        40,
        "Natural calcium for healthy beaks and eggs. Clip included.",
    ),
    p(
        "SKU-4003",
        "Perch Swing",
        Category::Bird,
        1_099,
        4,
        "sup-featherly",
        20,
        "A natural wood swing with colourful beads for budgies and cockatiels.",
    ),
    p(
        "SKU-5001",
        "Timothy Hay, 1 kg",
        Category::SmallPets,
        1_499,
        8,
        "sup-northwood",
        45,
        "Second-cut timothy hay, hand sorted. The everyday food for rabbits and guinea pigs.",
    ),
    p(
        "SKU-5002",
        "Hamster Hideout",
        Category::SmallPets,
        1_899,
        4,
        "sup-northwood",
        15,
        "A chew-safe wooden house with two doors and a lookout window.",
    ),
    p(
        "SKU-5003",
        "Guinea Pig Pellets, 2 kg",
        Category::SmallPets,
        1_799,
        6,
        "sup-northwood",
        35,
        "Timothy-based pellets with vitamin C, which guinea pigs cannot make themselves.",
    ),
];

/// Customers: id, name, email, street, city, postal code.
pub const CUSTOMERS: [(&str, &str, &str, &str, &str, &str); 12] = [
    (
        "cus_maya",
        "Maya Chen",
        "maya.chen@example.com",
        "1180 Commercial Dr",
        "Vancouver",
        "V5L 3X2",
    ),
    (
        "cus_ravi",
        "Ravi Patel",
        "ravi.patel@example.com",
        "88 King George Blvd",
        "Surrey",
        "V3T 2W1",
    ),
    (
        "cus_ines",
        "Inès Lavoie",
        "ines.lavoie@example.com",
        "402 Fort St",
        "Victoria",
        "V8W 1E7",
    ),
    (
        "cus_tom",
        "Tom Okafor",
        "tom.okafor@example.com",
        "1530 W 8th Ave",
        "Vancouver",
        "V6J 1T5",
    ),
    (
        "cus_sofia",
        "Sofia Rossi",
        "sofia.rossi@example.com",
        "77 Lonsdale Ave",
        "North Vancouver",
        "V7M 2E4",
    ),
    (
        "cus_ken",
        "Ken Watanabe",
        "ken.watanabe@example.com",
        "6060 Minoru Blvd",
        "Richmond",
        "V6Y 1Y2",
    ),
    (
        "cus_amara",
        "Amara Singh",
        "amara.singh@example.com",
        "2120 Bernard Ave",
        "Kelowna",
        "V1Y 6N1",
    ),
    (
        "cus_leo",
        "Leo Martin",
        "leo.martin@example.com",
        "350 Columbia St",
        "New Westminster",
        "V3L 1A6",
    ),
    (
        "cus_hana",
        "Hana Kim",
        "hana.kim@example.com",
        "4700 Kingsway",
        "Burnaby",
        "V5H 4M1",
    ),
    (
        "cus_omar",
        "Omar Haddad",
        "omar.haddad@example.com",
        "19 Victoria St",
        "Kamloops",
        "V2C 2A1",
    ),
    (
        "cus_grace",
        "Grace Lee",
        "grace.lee@example.com",
        "210 Front St",
        "Nanaimo",
        "V9R 5H7",
    ),
    (
        "cus_noah",
        "Noah Dubois",
        "noah.dubois@example.com",
        "15 Dewdney Trunk Rd",
        "Maple Ridge",
        "V2X 3E8",
    ),
];

/// Orders the seed places over the month.
pub const ORDERS: usize = 64;

/// A tiny deterministic generator, so the seed is the same every run.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }

    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % u64::try_from(n).unwrap_or(1)).unwrap_or(0)
    }
}

/// Why seeding stopped.
#[derive(Debug)]
pub struct SeedError(pub String);

impl std::fmt::Display for SeedError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SeedError {}

async fn run<A, S>(
    runtime: &Shared<S>,
    id: &str,
    command: A::Command,
    at_ms: i64,
) -> Result<(), SeedError>
where
    A: Aggregate<Id = String>,
    S: Store + 'static,
{
    let mut ctx = Ctx::new(at_ms);
    ctx.actor = Some("Sam Rivera".into());
    ctx.tenant = Some("admin".into());
    runtime
        .execute::<A>(&id.to_owned(), &command, &ctx)
        .await
        .map(|_| ())
        .map_err(|error| SeedError(format!("{} {id}: {error}", A::NAME)))
}

async fn settle<S: Store + 'static>(runtime: &Shared<S>, at_ms: i64) -> Result<(), SeedError> {
    driver::settle(runtime, &move || at_ms)
        .await
        .map_err(|error| SeedError(error.to_string()))
}

/// What [`seed_if_empty`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seeded {
    /// The log was empty, so a month of history was written.
    Now,
    /// The log already held this many events (an earlier seed, or real use), so nothing was
    /// written.
    Already(u64),
}

/// Seeds the store only if its event log is empty, so a database is seeded once and a restart
/// keeps what is there. To seed again, start from an empty database.
///
/// # Errors
/// As [`seed`], or the log head could not be read.
pub async fn seed_if_empty<S: Store + 'static>(
    runtime: &Shared<S>,
    now: i64,
) -> Result<Seeded, SeedError> {
    let head = runtime
        .store()
        .log_head()
        .await
        .map_err(|error| SeedError(error.to_string()))?;
    if head > 0 {
        return Ok(Seeded::Already(head));
    }
    seed(runtime, now).await?;
    Ok(Seeded::Now)
}

/// Seeds an empty store. `now` is the newest moment of history (orders run up to it).
///
/// # Errors
/// A command was refused or the store failed; the message names it.
pub async fn seed<S: Store + 'static>(runtime: &Shared<S>, now: i64) -> Result<(), SeedError> {
    let start = now - 30 * DAY_MS;
    let opening = start - DAY_MS;
    for (id, name, email, lead) in SUPPLIERS {
        let cmd = SupplierCommand::Register(Register {
            name: name.into(),
            email: email.into(),
            lead_time_days: lead,
        });
        run::<Supplier, S>(runtime, id, cmd, opening).await?;
    }
    for product in &PRODUCTS {
        let list = ProductCommand::List(List {
            name: product.name.into(),
            category: product.category,
            price: pawtrace::shared::dollar_input(product.price_cents),
            images: "/assets/products/paw-v1.svg".into(),
            variant_of: None,
            description: product.description.into(),
            reorder_point: product.reorder_point,
            supplier_id: product.supplier_id.into(),
        });
        run::<Product, S>(runtime, product.sku, list, opening).await?;
        let restock = ProductCommand::Restock(Restock {
            reference: "Opening stock".into(),
            qty: product.opening,
        });
        run::<Product, S>(runtime, product.sku, restock, opening + HOUR_MS).await?;
    }

    let mut rng = Lcg(2026);
    for n in 0..ORDERS {
        // Spread over the month, busier towards the end, with a time of day between 8 and 21.
        let day = i64::try_from((n * n * 30) / (ORDERS * ORDERS)).unwrap_or(0);
        let hour = 8 + i64::try_from(rng.below(13)).unwrap_or(0);
        let at = (start + day * DAY_MS).div_euclid(DAY_MS) * DAY_MS
            + hour * HOUR_MS
            + i64::try_from(rng.below(60)).unwrap_or(0) * 60_000;
        if at > now {
            continue;
        }
        let (customer_id, name, email, address, city, postal_code) =
            CUSTOMERS[rng.below(CUSTOMERS.len())];
        let cart_id = format!("cart_s{n:03}");
        let order_id = format!("ord_{:04}", 1001 + n);
        let lines = 1 + rng.below(3);
        for _ in 0..lines {
            let product = &PRODUCTS[rng.below(PRODUCTS.len())];
            // The filter is nearly sold out: keep it that way.
            if product.sku == "SKU-3002" {
                continue;
            }
            let qty = 1 + u32::try_from(rng.below(2)).unwrap_or(0);
            let add = CartCommand::AddItem(AddItem {
                sku: product.sku.into(),
                qty,
            });
            run::<Cart, S>(runtime, &cart_id, add, at).await?;
        }
        settle(runtime, at).await?;
        let declined = n % 17 == 9;
        let delivery = match rng.below(5) {
            0 => Delivery::Express,
            1 => Delivery::Pickup,
            _ => Delivery::Standard,
        };
        let checkout = CartCommand::CheckOut(CheckOut {
            order_id: order_id.clone(),
            customer_id: customer_id.into(),
            name: name.into(),
            email: email.into(),
            address: address.into(),
            city: city.into(),
            postal_code: postal_code.into(),
            delivery,
            card_number: if declined { DECLINED_CARD } else { GOOD_CARD }.into(),
        });
        if run::<Cart, S>(runtime, &cart_id, checkout, at + 4 * 60_000)
            .await
            .is_err()
        {
            // Every line was refused for stock: an abandoned cart.
            continue;
        }
        let checkout_at = at + 4 * 60_000;
        // Request is stamped at checkout_at. The second pass is after the configured delay,
        // still inside the timeout, so 4242 is paid and 0002 is declined.
        settle(runtime, checkout_at).await?;
        settle(
            runtime,
            checkout_at
                + i64::try_from(crate::driver::payment_config().delay_ms).unwrap_or(1_500)
                + 1,
        )
        .await?;
        if declined {
            continue;
        }
        let age = now - at;
        if age > 2 * DAY_MS {
            let carrier = if n % 3 == 0 {
                "Purolator"
            } else {
                "Canada Post"
            };
            run::<Order, S>(
                runtime,
                &order_id,
                OrderCommand::Ship(Ship {
                    carrier: carrier.into(),
                }),
                at + DAY_MS,
            )
            .await?;
        }
        if age > 5 * DAY_MS {
            run::<Order, S>(
                runtime,
                &order_id,
                OrderCommand::Deliver(Deliver {}),
                at + 3 * DAY_MS,
            )
            .await?;
        }
    }

    // Two carts that are still open, so stock is held right now.
    for (cart_id, sku, qty) in [("cart_open1", "SKU-1042", 2), ("cart_open2", "SKU-2013", 1)] {
        run::<Cart, S>(
            runtime,
            cart_id,
            CartCommand::AddItem(AddItem {
                sku: sku.into(),
                qty,
            }),
            now - HOUR_MS,
        )
        .await?;
    }
    settle(runtime, now - HOUR_MS).await?;

    // Purchase orders: received, submitted, drafted, cancelled.
    let pos = [
        ("PO-2301", "sup-trailhead", "SKU-1042", 24, 3_900, 3),
        ("PO-2302", "sup-northwood", "SKU-2012", 20, 1_200, 2),
        ("PO-2303", "sup-bluereef", "SKU-3002", 12, 1_900, 1),
        ("PO-2304", "sup-northwood", "SKU-2013", 10, 2_400, 0),
    ];
    for (i, (id, supplier, sku, qty, cost, stage)) in pos.into_iter().enumerate() {
        let at = now - i64::try_from(12 - i * 3).unwrap_or(0) * DAY_MS;
        let draft = PurchaseOrderCommand::Draft(Draft {
            supplier_id: supplier.into(),
            sku: sku.into(),
            qty,
            unit_cost_cents: cost,
        });
        run::<PurchaseOrder, S>(runtime, id, draft, at).await?;
        if stage >= 1 {
            run::<PurchaseOrder, S>(
                runtime,
                id,
                PurchaseOrderCommand::Submit(Submit {}),
                at + HOUR_MS,
            )
            .await?;
        }
        if stage >= 2 {
            run::<PurchaseOrder, S>(
                runtime,
                id,
                PurchaseOrderCommand::Receive(Receive {}),
                at + 5 * DAY_MS,
            )
            .await?;
        }
    }
    settle(runtime, now - DAY_MS).await?;

    // The CRM: notes and follow-ups, one of them overdue.
    let notes = [
        (
            "cus_maya",
            "Has two huskies. Asked about bulk pricing on the salmon kibble.",
        ),
        ("cus_ravi", "Prefers Pickup at YVR-1. Call before 5 pm."),
    ];
    for (customer, body) in notes {
        if runtime
            .load::<Customer>(&customer.to_owned())
            .await
            .is_ok_and(|l| l.version > 0)
        {
            run::<Customer, S>(
                runtime,
                customer,
                CustomerCommand::AddNote(AddNote { body: body.into() }),
                now - 2 * DAY_MS,
            )
            .await?;
        }
    }
    let follow_ups = [
        (
            "fu-0001",
            "cus_maya",
            day_of(now + 2 * DAY_MS),
            "Send a bulk quote for 4 bags of salmon kibble",
            false,
        ),
        (
            "fu-0002",
            "cus_ravi",
            day_of(now - 3 * DAY_MS),
            "Check the express order arrived in one piece",
            false,
        ),
        (
            "fu-0003",
            "cus_ines",
            day_of(now - 6 * DAY_MS),
            "Ask how the new litter is working out",
            true,
        ),
    ];
    for (id, customer, due_on, note, done) in follow_ups {
        let schedule = FollowUpCommand::Schedule(Schedule {
            customer_id: customer.into(),
            due_on,
            note: note.into(),
        });
        run::<FollowUp, S>(runtime, id, schedule, now - 8 * DAY_MS).await?;
        if done {
            run::<FollowUp, S>(
                runtime,
                id,
                FollowUpCommand::Complete(Complete {
                    outcome: "Happy with it; wants the 10 kg next time.".into(),
                }),
                now - 5 * DAY_MS,
            )
            .await?;
        }
    }
    Ok(())
}
