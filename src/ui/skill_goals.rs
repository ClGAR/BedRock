//! What friends want their AI to do, with the skills for it in plain words. All of them are in the list of
//! `bedrock-cloud`; one that is not there any more is left out.
//! Each was tried with `bedrock-cloud skills inspect` and passes the safety check, so "Download all" gets them all.

pub struct Goal {
    pub title: &'static str,
    pub picks: &'static [Pick],
}

/// Repository, name in the list, name for people, what it does.
pub struct Pick(pub &'static str, pub &'static str, pub &'static str, pub &'static str);

pub const GOALS: [Goal; 8] = [
    Goal {
        title: "Design a website or an app",
        picks: &[
            Pick("anthropics/skills", "frontend-design", "Website design", "Pages with a look of their own, not the usual AI look"),
            Pick("emilkowalski/skills", "emil-design-eng", "Nice details", "The small things that make an app feel good"),
            Pick("Leonxlnx/taste-skill", "taste-copywriting", "Words on the page", "Headlines, buttons and forms in normal language"),
            Pick("emilkowalski/skills", "animate", "Animations", "Movement that feels right, and only where it helps"),
            Pick("emilkowalski/skills", "mobile-native", "Good on a phone", "Makes a website feel like a real phone app"),
            Pick("vercel-labs/agent-skills", "web-design-guidelines", "Design check", "Checks a page against known good rules"),
            Pick("emilkowalski/skills", "ui-research", "Learn from others", "Looks at how the best apps solve it first"),
            Pick("nextlevelbuilder/ui-ux-pro-max-skill", "ui-ux-pro-max", "UI UX Pro Max", "Styles, colors, fonts and rules to look up for every screen"),
            Pick("anthropics/skills", "theme-factory", "Colors and fonts", "Ready styles for slides, documents and pages"),
        ],
    },
    Goal {
        title: "Write better notes and documents",
        picks: &[
            Pick("blader/humanizer", "humanizer", "Sound human", "Rewrites text that sounds like AI, with the same meaning"),
            Pick("anthropics/skills", "docx", "Word documents", "Makes, reads and changes Word files"),
            Pick("anthropics/skills", "pdf", "PDF files", "Reads, joins and splits PDF files"),
            Pick("anthropics/skills", "xlsx", "Excel tables", "Makes, reads and fixes spreadsheets"),
            Pick("anthropics/skills", "pptx", "PowerPoint", "Makes, reads and changes presentations"),
            Pick("anthropics/skills", "doc-coauthoring", "Write together", "Goes through a longer document with you, step by step"),
            Pick("obsidianmd/obsidian-skills", "obsidian-markdown", "Linked notes", "Notes with links, callouts and properties"),
            Pick("obsidianmd/obsidian-skills", "defuddle", "Save web pages", "Turns a web page into a clean note"),
            Pick("JimLiu/baoyu-skills", "baoyu-translate", "Translate", "Translates articles and documents"),
        ],
    },
    Goal {
        title: "Run a small business",
        picks: &[
            Pick("coreyhaines31/marketingskills", "offers", "A better offer", "Works out what to sell and why people would buy it"),
            Pick("coreyhaines31/marketingskills", "pricing", "Prices", "What to charge, and when to raise it"),
            Pick("coreyhaines31/marketingskills", "social", "Social media posts", "What to post on Instagram, TikTok, Facebook and more"),
            Pick("coreyhaines31/marketingskills", "copywriting", "Sales text", "Text for your home page and product pages"),
            Pick("coreyhaines31/marketingskills", "customer-research", "Know your customers", "What reviews and answers of customers really say"),
            Pick("coreyhaines31/marketingskills", "marketing-plan", "Marketing plan", "A full plan, with what to do first"),
            Pick("coreyhaines31/marketingskills", "emails", "Emails to customers", "Welcome mails and mails that bring people back"),
            Pick("coreyhaines31/marketingskills", "seo-audit", "Be found on Google", "Why a page does not show up in the search"),
            Pick("phuryn/pm-skills", "competitor-analysis", "Competitors", "What others do well, and where you can be better"),
            Pick("phuryn/pm-skills", "business-model", "Business on one page", "Your whole business in nine boxes"),
        ],
    },
    Goal {
        title: "Make a game",
        picks: &[
            Pick("gamedev-skills/awesome-gamedev-agent-skills", "game-loop", "From idea to game", "Builds a small playable game and keeps improving it"),
            Pick("gamedev-skills/awesome-gamedev-agent-skills", "game-feel", "Game feel", "Screen shake, hits and bounces that feel good"),
            Pick("gamedev-skills/awesome-gamedev-agent-skills", "game-ai", "Enemies", "Enemies that see you, follow you and find their way"),
            Pick("gamedev-skills/awesome-gamedev-agent-skills", "game-ui-ux", "Menus and health bars", "Game screens that are easy to read on every device"),
            Pick("gamedev-skills/awesome-gamedev-agent-skills", "audio-design", "Sound", "Music and sounds that fit together"),
            Pick("gamedev-skills/awesome-gamedev-agent-skills", "procedural-gen", "Random worlds", "Dungeons, land and loot that are new every time"),
            Pick("arjun988/blender-skills", "blender-modeler", "3D models", "Builds models in Blender"),
            Pick("arjun988/blender-skills", "lowpoly-style", "Low-poly look", "Simple 3D shapes with a strong mood"),
            Pick("arjun988/blender-skills", "animation", "3D animation", "Walking, running and fighting in Blender"),
        ],
    },
    Goal {
        title: "Write code and find bugs",
        picks: &[
            Pick("DietrichGebert/ponytail", "ponytail", "Ponytail", "The smallest change that solves it, and short answers"),
            Pick("obra/superpowers", "systematic-debugging", "Find the real cause", "Looks for the reason first, then repairs"),
            Pick("addyosmani/agent-skills", "debugging-and-error-recovery", "Get it working again", "For when something worked yesterday and is broken today"),
            Pick("getsentry/skills", "find-bugs", "Check my changes", "Looks for mistakes in what you just changed"),
            Pick("addyosmani/agent-skills", "security-and-hardening", "Close the holes", "Makes sign-in, forms and data safer"),
            Pick("trailofbits/skills", "supply-chain-risk-auditor", "Safe building blocks", "Checks the packages a project is made of"),
            Pick("anthropics/skills", "webapp-testing", "Try my website", "Clicks through your website and takes pictures"),
            Pick("addyosmani/agent-skills", "code-review-and-quality", "Second opinion", "Reviews code before it is used"),
            Pick("addyosmani/agent-skills", "test-driven-development", "Tests first", "Writes a test, then the code that passes it"),
        ],
    },
    Goal {
        title: "Plan and think with AI",
        picks: &[
            Pick("ayghri/i-have-adhd", "i-have-adhd", "I have ADHD", "Next step first, short lists. Goes into every guide"),
            Pick("addyosmani/agent-skills", "doubt-driven-development", "Second look", "Questions a decision before it is made"),
            Pick("addyosmani/agent-skills", "planning-and-task-breakdown", "Break it into steps", "Turns a big job into small tasks in order"),
            Pick("addyosmani/agent-skills", "idea-refine", "Sharpen an idea", "From a rough idea to something you can do"),
            Pick("obra/superpowers", "writing-plans", "Write the plan", "A clear plan before the work starts"),
            Pick("mattpocock/skills", "grill-me", "Hard questions", "Asks until the weak spots of a plan are found"),
            Pick("addyosmani/agent-skills", "interview-me", "What do I really want?", "One question at a time until it is clear"),
            Pick("mattpocock/skills", "teach", "Teach me", "Explains something new to you, step by step"),
            Pick("nidhinjs/prompt-master", "prompt-master", "Better prompts", "Writes good prompts for other AI tools"),
            Pick("mattpocock/skills", "handoff", "Continue later", "Sums up a chat so that another AI can go on"),
        ],
    },
    Goal {
        title: "Study and do research",
        picks: &[
            Pick("mattpocock/skills", "research", "Look it up", "Answers a question from good sources and saves it as a note"),
            Pick("K-Dense-AI/scientific-agent-skills", "literature-review", "Read the papers", "Finds and sums up what is known about a topic"),
            Pick("K-Dense-AI/scientific-agent-skills", "citation-management", "Sources", "Finds papers and writes the source list correctly"),
            Pick("K-Dense-AI/scientific-agent-skills", "scientific-writing", "Papers and reports", "Writes and checks scientific text"),
            Pick("K-Dense-AI/scientific-agent-skills", "statistical-analysis", "Statistics", "Picks the right test and explains the result"),
            Pick("K-Dense-AI/scientific-agent-skills", "matplotlib", "Charts", "Draws charts from your numbers"),
            Pick("K-Dense-AI/scientific-agent-skills", "hypothesis-generation", "Good questions", "Turns what you noticed into something you can test"),
            Pick("JimLiu/baoyu-skills", "baoyu-youtube-transcript", "Text of a video", "Gets the words of a YouTube video"),
        ],
    },
    Goal {
        title: "Make pictures, slides and videos",
        picks: &[
            Pick("anthropics/skills", "canvas-design", "Posters", "Posters and art as a picture or a PDF"),
            Pick("JimLiu/baoyu-skills", "baoyu-infographic", "Infographics", "Explains a topic in one picture"),
            Pick("JimLiu/baoyu-skills", "baoyu-slide-deck", "Slides", "Turns your text into slides"),
            Pick("cathrynlavery/diagram-design", "diagram-design", "Diagrams", "Flowcharts, timelines and more in your style"),
            Pick("Leonxlnx/taste-skill", "taste-brand-mark", "Logo", "A simple logo in one color"),
            Pick("Leonxlnx/taste-skill", "taste-illustrate", "Drawings", "Draws a product or the world of a game"),
            Pick("remotion-dev/skills", "remotion-create", "Videos", "Starts a video that is made with code"),
            Pick("remotion-dev/skills", "remotion-captions", "Captions", "Adds words to a video and styles them"),
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::super::data::{Value, parse_json};
    use super::*;

    #[test]
    fn every_pick_is_in_the_list() {
        let list = parse_json(include_str!("../../crates/bedrock-cloud/src/skills/catalog.json")).expect("json");
        let repos: Vec<&str> = list.list("sources").iter().map(|source| source.text("repo")).collect();
        let is_known = |pick: &Pick| {
            list.list("skills").iter().any(|skill| {
                let Value::List(items) = skill else { return false };
                let (Value::Number(source), Value::Text(name)) = (&items[0], &items[2]) else { return false };
                repos.get(*source as usize) == Some(&pick.0) && name == pick.1
            })
        };
        for goal in &GOALS {
            for pick in goal.picks {
                assert!(is_known(pick), "{} of {}", pick.1, pick.0);
                assert!(pick.2.chars().count() <= 24 && pick.3.chars().count() <= 62, "{} is too long", pick.2);
            }
        }
    }
}
