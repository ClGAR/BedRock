//! Sets of folders for different kinds of people. Each folder is a category with the words that
//! lead to it, so that notes find their place and AI tools find the notes.

use crate::categories::{self, Category};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Preset {
    pub name: &'static str,
    pub group: &'static str,
    /// Like `Meetings: meeting, call | Goals: goal`.
    folders: &'static str,
}

const fn preset(group: &'static str, name: &'static str, folders: &'static str) -> Preset {
    Preset { name, group, folders }
}

const YOU: &str = "You and your AI";
const BUILD: &str = "Building";
const CREATE: &str = "Creating";
const BUSINESS: &str = "Business";
const LEARN: &str = "Learning and teaching";
const CARE: &str = "Health and people";
const LIFE: &str = "Life and hobbies";

/// The one for people who do not want to think about folders.
pub const FEW: &str = "Few big folders";

pub const ALL: [Preset; 57] = [
    preset(YOU, FEW, "Projects: project | Design: inspiration, moodboard, branding, wireframe, mockup | Coding: code, snippet, snippets, api, programming, bug | AI: agent, prompt, prompts, llm, model | Knowledge: research, learning, reference, guide, idea, note | Archive: archived, old"),
    preset(YOU, "Personal AI", "How I think: mindset, belief, beliefs, opinion, opinions, values | How I talk: voice, tone, style, writing style | My routines: routine, routines, habit, habits | Things I use: tools, apps, setup, gear | My goals: goal, goals, dream, dreams | Conversations: conversation, chat, chats, prompt, prompts"),
    preset(YOU, "Planner", "Plans: plan, planning, roadmap | Tasks: task, todo, todos, checklist | Goals: goal, objective | Calendar: schedule, event, events, week, month | Reviews: review, reflection, retrospective"),
    preset(YOU, "Second brain", "Projects: project | Areas: area, responsibility | Resources: resource, reference, article | Ideas: idea, brainstorm | Archive: archived, old, done"),
    preset(YOU, "Deep thinker", "Questions: question, why | Ideas: idea, theory, concept | Arguments: argument, essay, debate | Books: book, reading, quote, quotes | Lessons: lesson, insight, insights"),
    preset(YOU, "Journal keeper", "Reflections: reflection, thoughts, feelings | Gratitude: grateful, thankful | Memories: memory, story, stories | Dreams: dream | Letters: letter"),
    preset(YOU, "Life admin", "Documents: document, contract, passport, insurance | Money: budget, bill, bills, tax, taxes | Home: house, rent, repair, repairs | Health: doctor, medicine | Contacts: contact, address, phone"),
    preset(BUILD, "Software engineer", "Projects: project, app, repo | Architecture: design doc, system design, adr, decision | Bugs: bug, issue, error, debug, incident | Code notes: code, snippet, snippets, api, library | Tasks: task, todo, backlog, sprint | Releases: release, deploy, deployment, version"),
    preset(BUILD, "Web developer", "Websites: website, site, landing page, web app | Components: component, ui, frontend, css | Backend: api, database, server | Clients: client | Bugs: bug, issue, error | Launches: launch, deploy, domain"),
    preset(BUILD, "Mobile developer", "Apps: app, android, ios | Screens: screen, ui, flow | Store pages: store, listing, screenshots | Bugs: bug, crash, issue | Feedback: review, reviews, user feedback | Releases: release, version, beta"),
    preset(BUILD, "Game developer", "Games: game, gdd | Mechanics: mechanic, gameplay, combat, system | World: level, map, story, lore, character, characters | Art and sound: art, model, animation, sound, music, vfx | Scripts: script, code, luau, lua | Playtests: playtest, bug, feedback, balance"),
    preset(BUILD, "AI builder", "Agents: agent, bot, assistant, automation | Prompts: prompt, system prompt | Models: model, llm, fine tuning | Datasets: dataset, data | Experiments: experiment, eval, evals, test, benchmark | Workflows: workflow, pipeline, mcp"),
    preset(BUILD, "Data scientist", "Datasets: dataset, data, sql | Analyses: analysis, notebook, query | Models: model, training, prediction | Experiments: experiment, hypothesis | Reports: report, dashboard, chart | Papers: paper, reference"),
    preset(BUILD, "DevOps engineer", "Runbooks: runbook, how to, procedure | Infrastructure: infra, server, cloud, network, kubernetes, docker | Incidents: incident, outage, postmortem | Monitoring: alert, metrics, logs | Changes: change, deploy, migration, release"),
    preset(BUILD, "Security researcher", "Findings: finding, vulnerability, cve | Targets: target, scope, recon | Tools: tool, script, payload | Writeups: writeup, report | Labs: lab, ctf, practice"),
    preset(BUILD, "Builder and maker", "Builds: build, project, prototype | Parts: part, parts, materials, supplier | Designs: design, drawing, cad, 3d print, blueprint | Tools: tool, machine, workshop | Test results: test, measurement, result"),
    preset(BUILD, "Architect", "Buildings: building, house, project, site | Drawings: drawing, plan, plans, section, elevation | Materials: material, concrete, wood, facade | Rules: code, regulation, permit, zoning | Clients: client, brief, meeting"),
    preset(BUILD, "Engineer", "Projects: project | Calculations: calculation, formula, load, simulation | Specifications: specification, spec, requirement, requirements, standard | Drawings: drawing, cad, schematic | Tests: test, inspection, measurement | Reports: report, meeting"),
    preset(BUILD, "Electronics and robotics", "Circuits: circuit, schematic, pcb | Firmware: code, arduino, firmware, esp32 | Parts: part, component, datasheet, sensor, motor | Robots: robot, mechanics, build | Tests: test, debug, measurement"),
    preset(CREATE, "Designer", "Projects: project, client | Inspiration: inspiration, moodboard, reference | Brand: branding, logo, identity, color, colors, typography | Screens: ui, ux, wireframe, mockup, component | Research: user research, interview, persona | Feedback: review, critique"),
    preset(CREATE, "Writer", "Drafts: draft, chapter, article, post | Characters: character | Worlds: world, setting, lore, place | Plots: plot, outline, scene | Research: source, reference | Ideas: idea, prompt"),
    preset(CREATE, "Blogger", "Drafts: draft, post, article | Published: live | Ideas: idea, topic, topics | Keywords: seo, keyword | Newsletter: newsletters, subscribers, email"),
    preset(CREATE, "YouTuber", "Videos: video, episode | Scripts: script, hook, intro | Ideas: idea, topic, title, titles | Thumbnails: thumbnail | Numbers: analytics, views, retention, stats | Sponsors: sponsor, brand deal, collab"),
    preset(CREATE, "Streamer", "Streams: stream, live | Clips: clip, highlight, short, shorts | Community: chat, discord, mods, viewers | Setup: obs, overlay, scene, camera, microphone | Sponsors: sponsor, deal"),
    preset(CREATE, "Social media creator", "Posts: post, caption, reel, reels, tiktok, story | Ideas: idea, trend, trends, hook, hooks | Calendar: schedule, content calendar | Numbers: analytics, followers, stats | Partners: collab, sponsor, brand"),
    preset(CREATE, "Podcaster", "Episodes: episode, recording | Guests: guest, interview | Show notes: transcript, show note | Ideas: idea, topic, question, questions | Sponsors: sponsor, ad, ads"),
    preset(CREATE, "Musician", "Songs: song, track, demo | Lyrics: lyric, verse, chorus | Theory: chord, chords, scale, scales | Practice: exercise, rehearsal | Shows: gig, concert, setlist, tour | Gear: instrument, plugin, amp"),
    preset(CREATE, "Photographer", "Shoots: shoot, session, wedding, portrait | Locations: location, spot | Editing: edit, preset, lightroom, photoshop | Clients: client, booking, invoice | Gear: camera, lens, light"),
    preset(CREATE, "Filmmaker", "Films: film, movie, documentary | Scripts: script, screenplay, dialogue | Shots: shot, storyboard, shot list | Crew: cast, actor, actors | Schedule: shooting day, location, call sheet | Editing: edit, sound, color"),
    preset(CREATE, "Artist", "Artworks: artwork, painting, drawing, sculpture | Sketches: sketch, study, idea | Techniques: technique, tutorial, brush, color | Commissions: commission, client, order | Shows: exhibition, gallery"),
    preset(CREATE, "Animator and 3D artist", "Animations: animation, walk cycle, keyframe | Models: model, mesh, sculpt, character | Rigs: rig, rigging, bones | Materials: material, texture, shader, lighting | References: reference, tutorial | Renders: render, export"),
    preset(BUSINESS, "Entrepreneur", "Ideas: idea, opportunity | Business plan: strategy, vision, plan, pitch, model | Customers: customer, interview, feedback, user | Money: finance, budget, revenue, investor, funding, pricing | Marketing: launch, campaign, brand | Team: hiring, meeting, partner"),
    preset(BUSINESS, "Startup founder", "Product: feature, roadmap, mvp | Customers: customer, user, interview | Fundraising: investor, pitch, funding, deck | Metrics: metric, growth, kpi, kpis | Team: hiring, hire, culture | Decisions: decision, strategy"),
    preset(BUSINESS, "Freelancer", "Clients: client | Projects: project, job, gig | Proposals: proposal, quote, offer, contract | Invoices: invoice, payment, tax | Portfolio: case study, testimonial | Leads: lead, outreach"),
    preset(BUSINESS, "Online shop owner", "Products: product, listing, inventory, stock | Orders: order, shipping, return, returns | Suppliers: supplier, vendor, sourcing | Customers: customer, support, review, reviews | Marketing: ad, ads, campaign, promo, discount | Money: sales, profit, cost, costs"),
    preset(BUSINESS, "Product manager", "Roadmap: plan, quarter, okr, okrs | Features: feature, prd, spec, story | Research: user research, interview, competitor, competitors | Feedback: request, requests, support | Metrics: metric, kpi, analytics, experiment | Meetings: meeting, sync, standup"),
    preset(BUSINESS, "Project manager", "Projects: project | Timelines: timeline, schedule, milestone, plan | Tasks: task, action items, todo | Risks: risk, issue, blocker | Meetings: meeting, minutes, agenda | Reports: report, status"),
    preset(BUSINESS, "Marketer", "Campaigns: campaign, launch, ad, ads | Content: post, blog, copy, video | Audience: persona, customer, segment | Channels: seo, email, social, newsletter | Results: analytics, report, metric, metrics | Brand: branding, voice, competitor"),
    preset(BUSINESS, "Sales", "Leads: lead, prospect, prospects | Deals: deal, proposal, quote, negotiation | Accounts: account, customer, client | Calls: call, meeting, demo | Playbook: script, objection, objections, pitch | Targets: target, forecast, commission"),
    preset(BUSINESS, "Consultant", "Clients: client, engagement | Proposals: proposal, scope, contract | Workshops: workshop, meeting, interview | Deliverables: deliverable, report, presentation, slides | Methods: framework, method, template, research"),
    preset(BUSINESS, "Manager and team lead", "People: 1 1, one on one, feedback, performance | Meetings: meeting, agenda, minutes | Goals: goal, okr, okrs, plan | Decisions: decision, policy | Hiring: candidate, interview, onboarding | Projects: project, status"),
    preset(BUSINESS, "Accountant", "Clients: client | Taxes: tax, vat, return | Reports: report, balance sheet, statement, audit | Rules: law, regulation, standard, ifrs, gaap | Deadlines: deadline, closing, calendar"),
    preset(BUSINESS, "Investor notes", "Companies: company, stock, stocks, startup | Research: thesis, analysis, report, earnings | Markets: market, sector, economy, crypto | Portfolio: position, positions, trade, trades | Lessons: lesson, mistake, mistakes, rule"),
    preset(BUSINESS, "Real estate agent", "Listings: listing, property, apartment, house | Buyers: buyer, tenant, tenants, lead | Sellers: seller, owner, landlord | Viewings: viewing, open house, visit | Paperwork: contract, offer, closing, mortgage"),
    preset(BUSINESS, "Lawyer", "Cases: case, matter, dispute | Clients: client, intake | Contracts: contract, agreement, clause | Law: statute, regulation, ruling, precedent | Hearings: hearing, court, deadline, filing"),
    preset(LEARN, "Student", "Classes: class, lecture, course, subject | Homework: assignment, assignments, exercise | Exams: exam, test, quiz, revision | Essays: essay, paper, thesis, presentation | Reading: book, chapter, article | Study plans: plan, schedule, semester"),
    preset(LEARN, "Teacher", "Lessons: lesson, lesson plan, unit | Classes: class, student, students, grades | Worksheets: worksheet, exercise, homework, activity | Tests: test, quiz, exam | Parents: parent, meeting | Curriculum: syllabus, standard, year plan"),
    preset(LEARN, "Researcher", "Papers: paper, article, literature, citation | Experiments: experiment, method, protocol | Data: dataset, result, results, analysis | Ideas: idea, hypothesis, question | Writing: manuscript, draft, abstract, thesis | Grants: grant, funding, conference"),
    preset(LEARN, "Language learner", "Words: word, vocabulary, vocab, phrase, phrases | Grammar: verb, verbs, tense, conjugation | Practice: exercise, speaking, listening, conversation | Texts: text, reading, song, movie | Mistakes: mistake, correction"),
    preset(LEARN, "Self-learner", "Courses: course, tutorial, lesson | Skills to learn: learning, practice | Books: book, summary | Notes by topic: topic, concept, cheatsheet | Projects: project, exercise | Study plans: plan, schedule, goal"),
    preset(LEARN, "Librarian and reader", "Books: book, novel, author | Reading list: to read, wishlist | Quotes: quote, highlight, highlights | Summaries: summary, review | Topics: topic, theme"),
    preset(CARE, "Doctor and nurse", "Conditions: condition, disease, diagnosis, symptom, symptoms | Treatments: treatment, drug, drugs, dose, therapy | Procedures: procedure, protocol, checklist | Studies: study, guideline, paper | Shifts: shift, handover, roster"),
    preset(CARE, "Therapist and coach", "Sessions: session, meeting | Methods: exercise, technique, worksheet, cbt | Goals: goal, progress, plan | Training: course, supervision, book | Practice admin: invoice, booking, marketing"),
    preset(CARE, "Fitness", "Workouts: workout, training, exercise, gym, run | Nutrition: meal, meals, diet, protein, calories | Progress: weight, measurement, record, pr | Programs: program, plan, routine | Recovery: sleep, injury, stretching"),
    preset(LIFE, "Family and home", "Family: kids, child, school, birthday, baby | Meals: recipe, recipes, meal, groceries, shopping | House: home, repair, cleaning, garden | Money: budget, bill, bills | Trips: trip, vacation, holiday | Health: doctor, medicine, vaccine"),
    preset(LIFE, "Cook", "Recipes: recipe, dish, bake, dessert | Meal plans: meal plan, menu, week | Shopping: groceries, ingredient, ingredients | Techniques: technique, temperature, knife | Restaurants: restaurant, cafe"),
    preset(LIFE, "Traveler", "Trips: trip, itinerary, vacation | Places: place, city, country, hotel, restaurant | Bookings: booking, flight, flights, ticket, visa | Packing: packing list, gear | Travel stories: story, travel diary, photo, photos"),
];

pub fn find(name: &str) -> Option<&'static Preset> {
    ALL.iter().find(|preset| preset.name.eq_ignore_ascii_case(name.trim()))
}

impl Preset {
    pub fn folders(&self) -> impl Iterator<Item = Category> + use<> {
        self.folders.split('|').filter_map(categories::parse)
    }

    pub fn fits(&self, typed: &str) -> bool {
        let text = format!("{} {} {}", self.name, self.group, self.folders).to_lowercase();
        typed.to_lowercase().split_whitespace().all(|word| text.contains(word))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_preset_has_a_few_folders_of_its_own() {
        let mut names = HashSet::new();
        for preset in ALL {
            assert!(names.insert(preset.name.to_lowercase()), "{} is there twice", preset.name);
            let folders: Vec<Category> = preset.folders().collect();
            assert_eq!(folders.len(), preset.folders.split('|').count(), "{}", preset.name);
            assert!((5..=6).contains(&folders.len()), "{}", preset.name);
            let mut words = HashSet::new();
            for word in folders.iter().flat_map(|folder| folder.words.iter().collect::<HashSet<_>>()) {
                assert!(words.insert(word.clone()), "{}: {word} leads to two folders", preset.name);
            }
            assert_eq!(find(preset.name), Some(&preset));
        }
        assert!(ALL.iter().filter(|preset| preset.fits("lecture")).any(|preset| preset.name == "Student"));
        assert!(find("nobody").is_none());
    }
}
