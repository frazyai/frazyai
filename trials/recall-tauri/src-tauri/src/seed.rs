// SPDX-License-Identifier: AGPL-3.0-only
//! Made-up chats for the sandbox archive: a few hand-written ones to search for, plus generated filler
//! so search speed can be measured on a realistic size. Nothing here is real.
use chatrecall_core::archive;
use chatrecall_core::json::Json;
use chatrecall_core::models::{ConversationIn, MessageIn};
use chatrecall_core::rusqlite::Connection;

pub const SOURCE: &str = "frazy-trial";
const DAY: i64 = 86_400_000;
/// 2026-01-05, the first made-up chat.
const START: i64 = 1_767_571_200_000;

/// (title, [(role, text)])
const CHATS: &[(&str, &[(&str, &str)])] = &[
    ("Sourdough starter rescue", &[
        ("user", "My sourdough starter smells like nail polish remover. Is it dead?"),
        ("assistant", "Not dead, just hungry. That acetone smell means the yeast ran out of food. Feed it twice a day at a 1:1:1 ratio of starter, flour and water for three days and keep it around 24 °C."),
        ("user", "Rye flour or white?"),
        ("assistant", "A spoon of rye in each feeding wakes it up faster; it has more nutrients for the yeast."),
    ]),
    ("Why rivers meander", &[
        ("user", "Why do rivers bend instead of running straight?"),
        ("assistant", "Water flows faster on the outside of a bend, eroding that bank, and slower on the inside, where it drops sand and gravel. Small bends grow into big loops called meanders, and an oxbow lake forms when the river cuts across a loop."),
    ]),
    ("Bike trip along the Danube", &[
        ("user", "I'm planning a five-day bike trip along the Danube from Passau to Vienna. How far per day?"),
        ("assistant", "The route is about 320 km and nearly flat, so roughly 65 km a day is comfortable, with time for Melk Abbey and the Wachau valley."),
        ("user", "Do I need to book places to sleep?"),
        ("assistant", "In July and August yes, the Wachau fills up. Look for bike-friendly guesthouses that store bikes overnight."),
    ]),
    ("Tomato plants with yellow leaves", &[
        ("user", "The lower leaves of my tomato plants are turning yellow."),
        ("assistant", "Lower leaves yellowing first usually means a nitrogen shortage or uneven watering. Remove the yellow leaves, water deeply twice a week at the base, and add compost or a balanced fertiliser."),
    ]),
    ("Learning the C major scale on piano", &[
        ("user", "What fingering should I use for C major with the right hand?"),
        ("assistant", "1-2-3, then tuck the thumb under to play F, then 1-2-3-4-5: C D E with 1 2 3, F G A B C with 1 2 3 4 5. Practise slowly with a metronome at 60."),
    ]),
    ("Board game night ideas", &[
        ("user", "Six friends, two hours, nobody wants anything too long. What games?"),
        ("assistant", "Try a cooperative word game, a quick bluffing game with hidden roles, and a drawing game to finish. Keep rules explanations under five minutes each."),
    ]),
    ("Fixing a dripping kitchen tap", &[
        ("user", "My kitchen tap drips even when it's closed tight."),
        ("assistant", "On a compression tap the washer is worn; on a mixer tap it's usually the cartridge. Turn off the water under the sink first, then take the handle off and bring the old part to the shop to match it."),
    ]),
    ("Choosing a first telescope", &[
        ("user", "What telescope is good for a beginner who wants to see Saturn's rings?"),
        ("assistant", "A 130 mm reflector on a simple mount shows the rings and Jupiter's moons clearly. Aperture matters more than magnification; ignore boxes promising 500x."),
    ]),
    ("Vegetable curry for eight", &[
        ("user", "I need a vegetable curry recipe for eight people, not too spicy."),
        ("assistant", "Soften two onions, garlic and ginger, add curry powder and cumin, then chickpeas, sweet potato, cauliflower and two tins of coconut milk. Simmer 25 minutes, add spinach at the end and serve with rice."),
    ]),
    ("Sleep schedule after a night shift", &[
        ("user", "How do I get back to a normal sleep schedule after a week of night shifts?"),
        ("assistant", "Shift bedtime one or two hours earlier each day, get bright light in the morning, avoid caffeine after noon, and keep the bedroom dark and cool."),
    ]),
    ("Spreadsheet formula for running totals", &[
        ("user", "How do I make a running total in column C of the values in column B?"),
        ("assistant", "In C2 write =SUM($B$2:B2) and fill it down. The fixed start and moving end make each row add up everything so far."),
    ]),
    ("Repotting a fiddle-leaf fig", &[
        ("user", "When should I repot my fiddle-leaf fig?"),
        ("assistant", "In spring, when roots circle the bottom of the pot. Go only one size up and use a well-draining mix; too big a pot keeps the soil wet and rots the roots."),
    ]),
    ("Writing a polite reminder email", &[
        ("user", "Help me write a polite reminder that an invoice is two weeks overdue."),
        ("assistant", "Subject: Friendly reminder: invoice 1042. Hi, I hope all is well. Invoice 1042, sent on the 3rd, is now two weeks past due. Could you let me know when payment is planned? Thanks."),
    ]),
    ("Marathon training plan", &[
        ("user", "I can run 10 km. Can I be ready for a marathon in 16 weeks?"),
        ("assistant", "Yes, with four runs a week: one long run growing from 14 to 32 km, one tempo run, two easy runs, and a cut-back week every fourth week. Taper for the last two weeks."),
    ]),
    ("Python list comprehension question", &[
        ("user", "How do I keep only the even numbers from a list in Python?"),
        ("assistant", "evens = [n for n in numbers if n % 2 == 0]"),
    ]),
    ("Birdwatching in early spring", &[
        ("user", "Which birds can I hear singing in a park in early spring?"),
        ("assistant", "Robins, blackbirds, great tits with their two-note 'teacher, teacher', and wrens, which are tiny but very loud. Early morning is best."),
    ]),
    ("Packing list for a rainy hiking weekend", &[
        ("user", "What should I pack for two days of hiking in the rain?"),
        ("assistant", "A waterproof jacket and trousers, a fleece, quick-dry layers, spare socks in a dry bag, a pack cover, a map in a sleeve, a head torch and food that's easy to eat standing up."),
    ]),
    ("Explaining compound interest to a teenager", &[
        ("user", "How do I explain compound interest to my teenager?"),
        ("assistant", "Interest earns interest. Put 100 in at 5% and after a year you have 105; the next year's 5% is on 105, not 100. Over decades the curve bends upward, so starting early matters more than starting big."),
    ]),
    ("Cleaning a cast iron pan", &[
        ("user", "I left my cast iron pan wet and now it's rusty."),
        ("assistant", "Scrub the rust off with steel wool, rinse, dry it on the stove, then rub in a thin layer of oil and bake it upside down at 230 °C for an hour."),
    ]),
    ("Learning Spanish verbs", &[
        ("user", "What's the easiest way to remember Spanish present-tense endings?"),
        ("assistant", "Learn the -ar pattern first: -o, -as, -a, -amos, -áis, -an. The -er and -ir verbs swap the a for an e, almost everywhere. Practise with ten common verbs aloud each day."),
    ]),
    ("Choosing paint for a bathroom", &[
        ("user", "What paint should I use in a bathroom without a window?"),
        ("assistant", "A mould-resistant satin or semi-gloss bathroom paint; it handles steam better than matt. Run an extractor fan during and after showers."),
    ]),
    ("Kid's birthday party games", &[
        ("user", "Games for eight six-year-olds at a birthday party?"),
        ("assistant", "Musical statues, a treasure hunt with picture clues, pass the parcel and a balloon race. Keep each game short and have a calm activity like decorating cupcakes at the end."),
    ]),
    ("Understanding a phone bill", &[
        ("user", "Why is my phone bill higher than my plan price?"),
        ("assistant", "Look for roaming charges, calls to premium numbers, a device instalment, or an introductory discount that ended. The itemised section lists each extra."),
    ]),
    ("Night photography settings", &[
        ("user", "What camera settings for photographing stars?"),
        ("assistant", "Tripod, manual focus on a bright star, widest aperture, ISO 3200, and an exposure under 20 seconds with a wide lens so the stars don't trail."),
    ]),
];

const WORDS: &[&str] = &[
    "garden", "kitchen", "budget", "travel", "printer", "battery", "weather", "recipe", "meeting",
    "schedule", "invoice", "laptop", "window", "coffee", "music", "library", "museum", "train",
    "ticket", "holiday", "project", "report", "summary", "question", "answer", "problem",
    "solution", "idea", "plan", "list", "photo", "camera", "garage", "bicycle", "market", "bakery",
    "cheese", "pasta", "salad", "soup", "winter", "summer", "autumn", "spring", "morning",
    "evening", "weekend", "holiday", "family", "friend",
];

struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) as usize
    }
    fn word(&mut self) -> &'static str {
        WORDS[self.next() % WORDS.len()]
    }
    fn sentence(&mut self, n: usize) -> String {
        let mut s: Vec<&str> = (0..n).map(|_| self.word()).collect();
        s.insert(1, "and the");
        s.join(" ")
    }
}

fn save(
    conn: &Connection,
    id: &str,
    title: &str,
    at: i64,
    msgs: &[(String, String)],
) -> Result<(), String> {
    let conv = ConversationIn {
        source: SOURCE.into(),
        source_id: id.into(),
        title: Some(title.into()),
        model: Some("made-up".into()),
        system_prompt: None,
        created_at: Some(at),
        updated_at: Some(at + 60_000),
        metadata: Json::empty_object(),
    };
    let messages: Vec<MessageIn> = msgs
        .iter()
        .enumerate()
        .map(|(i, (role, content))| MessageIn {
            key: format!("m{i}"),
            position: i as i64,
            role: role.clone(),
            content: content.clone(),
            thinking: None,
            model: None,
            created_at: Some(at + i as i64 * 10_000),
            metadata: Json::empty_object(),
        })
        .collect();
    archive::sync_conversation(conn, &conv, &messages, at + 120_000).map_err(|e| e.to_string())?;
    Ok(())
}

/// Write the hand-written chats and `filler` generated ones. Returns (chats, messages) written.
pub fn seed(conn: &Connection, filler: usize) -> Result<(usize, usize), String> {
    let mut msgs_total = 0;
    for (i, (title, msgs)) in CHATS.iter().enumerate() {
        let m: Vec<(String, String)> = msgs
            .iter()
            .map(|(r, t)| (r.to_string(), t.to_string()))
            .collect();
        msgs_total += m.len();
        save(
            conn,
            &format!("hand-{i}"),
            title,
            START + i as i64 * 7 * DAY,
            &m,
        )?;
    }
    let mut rng = Lcg(42);
    for i in 0..filler {
        let title = format!("{} {} notes", rng.word(), rng.word());
        let m: Vec<(String, String)> = (0..6)
            .map(|k| {
                let role = if k % 2 == 0 { "user" } else { "assistant" };
                let n = 8 + rng.next() % 30;
                (role.to_string(), rng.sentence(n))
            })
            .collect();
        msgs_total += m.len();
        save(
            conn,
            &format!("filler-{i}"),
            &title,
            START + (i as i64 % 340) * DAY + i as i64 * 1000,
            &m,
        )?;
    }
    Ok((CHATS.len() + filler, msgs_total))
}
