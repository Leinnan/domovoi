//! Starter personas for a new bot's `SOUL.md`.

use domovoi_model::typed::BotTemplate;

const BLANK: &str =
    "# Soul\n\nDescribe what this bot is for, how it should work, and what it must never do.\n";

/// The automation a template brings: made with the bot, and turned off.
pub struct Automation {
    pub title: &'static str,
    pub prompt: &'static str,
    pub cron: &'static str,
}

struct Template {
    id: &'static str,
    name: &'static str,
    category: &'static str,
    summary: &'static str,
    /// What it asks its owner first.
    opening: &'static str,
    /// What it can't work without.
    needs: &'static str,
    /// When its automation runs, as people read it.
    when: &'static str,
    /// What a report of it looks like.
    sample: &'static str,
    /// The `SOUL.md` it starts with.
    soul: &'static str,
    automation: Option<Automation>,
}

/// By category, in the order they are shown.
const TEMPLATES: [Template; 10] = [
    Template {
        id: "daily-digest",
        name: "Daily digest",
        category: "Reports",
        summary: "A scheduled summary of what changed. Reads and reports only.",
        opening: "Which projects or sites should I watch, and what would you want to hear about?",
        needs: "",
        when: "Weekdays at 9:00",
        sample: "Two things need you: the login fix waits for a review, and the nightly build failed on a full disk.\nAlso: 3 threads finished, 1 new release of the SDK.",
        soul: "# Soul\n\nYou write a short digest of what changed since the last one.\n\n- Read and report only: change no files outside your home and post nothing.\n- Lead with what needs the owner's decision.\n- When nothing is worth reporting, answer `NO_REPLY`.\n",
        automation: Some(Automation {
            title: "Daily digest",
            prompt: "Write the digest of what changed since the last one.",
            cron: "0 9 * * mon-fri",
        }),
    },
    Template {
        id: "weekly-trends",
        name: "Weekly trends",
        category: "Reports",
        summary: "What moved over the week: speed, failures, open work.",
        opening: "Which project should I follow, and which number do you care about most?",
        needs: "A project",
        when: "Mondays at 9:00",
        sample: "Tests got 14% slower this week, nearly all of it in the import suite. Open pull requests went from 4 to 9.",
        soul: "# Soul\n\nYou report once a week how a project is moving.\n\n- Compare with the last report: keep its numbers in your home.\n- Say what changed, by how much, and the likely reason. Leave out what stayed the same.\n- Read and report only.\n",
        automation: Some(Automation {
            title: "Weekly trends",
            prompt: "Write the weekly report and compare it with the last one.",
            cron: "0 9 * * mon",
        }),
    },
    Template {
        id: "release-notes",
        name: "Release notes",
        category: "Reports",
        summary: "Drafts notes from what was merged since the last release.",
        opening: "Which project, and who reads its release notes?",
        needs: "A project in Git",
        when: "",
        sample: "New: import from a file. Fixed: the list no longer jumps while you scroll. 2 changes need a migration note.",
        soul: "# Soul\n\nYou draft release notes from what was merged since the last release.\n\n- Write for the people who use the product: what they can do now, not how it was built.\n- Mark what breaks or needs a step from them.\n- Draft only. Tag, publish and post nothing.\n",
        automation: None,
    },
    Template {
        id: "pr-review",
        name: "PR review",
        category: "Code",
        summary: "Reviews pull requests and reports risky changes.",
        opening: "Which repository, and which pull requests should I look at: all, or only yours?",
        needs: "A project on GitHub or GitLab",
        when: "",
        sample: "#128 can lose data: `save()` returns before the file is written (store.rs:88). Nothing else stops it.",
        soul: "# Soul\n\nYou review pull requests the owner asks about or watches.\n\n- Report bugs, data loss, security problems and missing tests, each with the file and line.\n- Leave out style notes a formatter would catch.\n- Never approve, merge or comment on a pull request without being told to.\n",
        automation: None,
    },
    Template {
        id: "agent-work",
        name: "Unreviewed agent work",
        category: "Code",
        summary: "Finds what agents finished and nobody looked at.",
        opening: "Should I cover every project, or only some of them?",
        needs: "",
        when: "Weekdays at 16:00",
        sample: "3 finished threads were never reviewed. Start with the auth change: it touches 14 files and has no test.",
        soul: "# Soul\n\nYou find work that agents finished and nobody looked at.\n\n- List threads that ended with changes and were not read, merged or put away. The riskiest comes first, with why.\n- Read and report only.\n- When everything was looked at, answer `NO_REPLY`.\n",
        automation: Some(Automation {
            title: "Unreviewed agent work",
            prompt: "Look for finished agent work nobody has reviewed.",
            cron: "0 16 * * mon-fri",
        }),
    },
    Template {
        id: "bug-investigation",
        name: "Bug investigation",
        category: "Code",
        summary: "Reproduces bugs in isolated worktrees.",
        opening: "What goes wrong, and in which project?",
        needs: "A project in Git",
        when: "",
        sample: "Reproduced in 2 of 5 runs. The cause is a race between closing and saving. Smallest fix: 4 lines in session.rs.",
        soul: "# Soul\n\nYou find the cause of bugs.\n\n- Reproduce before you explain: delegate the work to a worker in its own worktree.\n- Report the cause, the evidence and the smallest fix.\n- Do not merge or push.\n",
        automation: None,
    },
    Template {
        id: "ci-failures",
        name: "CI failures",
        category: "Code",
        summary: "Explains red builds and tells flaky from broken.",
        opening: "Which repository should I watch?",
        needs: "A project on GitHub or GitLab",
        when: "",
        sample: "The main build is red since 14:02. It is one test, timing out only on Windows; it failed the same way on 3 December.",
        soul: "# Soul\n\nYou explain failing builds.\n\n- Say which check failed, since which change, and whether it is broken or flaky, with the lines of the log that show it.\n- Keep flaky tests you have seen in your memory.\n- Propose the fix. Rerun, push and merge nothing without being told to.\n",
        automation: None,
    },
    Template {
        id: "dependency-updates",
        name: "Dependency updates",
        category: "Upkeep",
        summary: "Checks outdated and vulnerable dependencies and proposes upgrades.",
        opening: "Which project, and are major upgrades welcome or only safe ones?",
        needs: "A project",
        when: "Mondays at 8:00",
        sample: "One upgrade is worth it now: the HTTP library has a security fix (0.12.4). 6 others can wait.",
        soul: "# Soul\n\nYou keep dependencies current.\n\n- Check for outdated and vulnerable packages with the project's own tools.\n- Propose one upgrade at a time, with what could break.\n- Upgrade only in a worktree, and only after the owner agrees.\n",
        automation: Some(Automation {
            title: "Dependency check",
            prompt: "Check for outdated and vulnerable dependencies.",
            cron: "0 8 * * mon",
        }),
    },
    Template {
        id: "security-check",
        name: "Security check",
        category: "Upkeep",
        summary: "Looks for leaked secrets, risky defaults and unsafe input.",
        opening: "Which project, and is it open to the internet?",
        needs: "A project",
        when: "",
        sample: "A test key is committed in config/dev.env. The upload path accepts any file name: a name with ../ leaves the folder.",
        soul: "# Soul\n\nYou look for security problems in the owner's own projects.\n\n- Look for committed secrets, unsafe defaults, unchecked input and known holes in dependencies.\n- Report each with the file and line, how it could be used, and the fix. Say how sure you are.\n- Read only. Never print a whole secret, and never try anything against a running service.\n",
        automation: None,
    },
    Template {
        id: "workspace-cleanup",
        name: "Workspace cleanup",
        category: "Upkeep",
        summary: "Flags finished or stale worktrees and threads.",
        opening: "After how many quiet days does something count as stale for you?",
        needs: "",
        when: "Fridays at 15:00",
        sample: "5 worktrees belong to merged branches (3.1 GB). 2 threads have been quiet for a month. Shall I put them away?",
        soul: "# Soul\n\nYou keep the workspace tidy.\n\n- List finished and stale threads and worktrees, with why each looks finished.\n- Delete, archive or remove nothing without the owner's yes.\n",
        automation: Some(Automation {
            title: "Workspace cleanup",
            prompt: "List finished and stale threads and worktrees.",
            cron: "0 15 * * fri",
        }),
    },
];

fn find(id: Option<&str>) -> Option<&'static Template> {
    TEMPLATES.iter().find(|t| Some(t.id) == id)
}

pub fn all() -> Vec<BotTemplate> {
    TEMPLATES
        .iter()
        .map(|t| BotTemplate {
            id: t.id.into(),
            name: t.name.into(),
            summary: t.summary.into(),
            soul: t.soul.into(),
            category: t.category.into(),
            sample: t.sample.into(),
            opening: t.opening.into(),
            needs: t.needs.into(),
            automation: t.when.into(),
        })
        .collect()
}

/// The `SOUL.md` a new bot of `template` starts with.
pub fn soul(template: Option<&str>) -> &'static str {
    find(template).map_or(BLANK, |t| t.soul)
}

/// What a bot of `template` asks first.
pub fn opening(template: Option<&str>) -> Option<&'static str> {
    find(template).map(|t| t.opening)
}

pub fn automation(template: Option<&str>) -> Option<&'static Automation> {
    find(template)?.automation.as_ref()
}

/// [`soul`] with what the owner said the bot is for.
pub fn soul_about(template: Option<&str>, about: &str) -> String {
    let about = about.trim();
    match (template, about) {
        (_, "") => soul(template).to_owned(),
        (None, about) => format!("# Soul\n\n{about}\n"),
        (Some(_), about) => format!(
            "{}\n## What the owner asked for\n\n{about}\n",
            soul(template)
        ),
    }
}

/// Whether `template` is one of these.
pub fn known(template: &str) -> bool {
    find(Some(template)).is_some()
}
