# Orchestrating several models

One prompt can give parts of a job to different models, even models from different providers and subscriptions, and have them check each other's work. Mention each model with `@` in the composer and say what it should do. The thread's agent hands each part to its model as a delegated task, follows the tasks, and puts their results together.

> Plan the level loader. Have `@GPT-5.5` write it, `@DeepSeek V4` review it for edge cases, and `@Qwen3 Coder` on my desktop write the tests.

## Mentioning a model, a thread or a machine

Type `@` in the composer and then part of a name. The list shows, in this order:

- **Threads** whose title matches, with their project (up to 5, the current thread left out).
- **Linked machines** that match (up to 3). These appear only when [Linked environments](remote-access.md#delegate-work-to-another-machine) is on and the machine is linked.
- **Models** of every provider that is ready (up to 8), a [model service](model-services.md)'s models among them, labelled with their provider and service.
- **Files and folders** of the project, as before.

Threads, machines and models appear once you have typed two characters, so a bare `@` still lists files. Each word you type must start a word of the name: `@gpt 5` finds GPT-5.5.

A pick is written into the prompt as plain text:

| Pick | Written as |
| --- | --- |
| A model | `model:codex/gpt-5.5` |
| A model on a service | `model:claudeAgent/deepseek-v4@service-…` |
| A thread | `thread:<thread id>` |
| A machine | `machine:<environment id>` |
| A file | `@src/main.rs` |

Because the mention is plain text, it works the same in every app, in a copied prompt and in a scheduled task. In a sent message, the apps show a mention as a chip with the model's, thread's or machine's name. Tap or click a thread's chip to open it.

## What the agent does with them

- **A model**: the agent gives that model its part as a delegated task, in a new thread of the same project. This holds even when the model belongs to the agent's own provider, so you can see the task's thread. Mentioning a model counts as asking for it, so the agent does not need to ask before switching.
- **A thread**: the agent reads that thread before it uses the thread's work.
- **A machine**: the agent runs that part on the linked machine. See [Another machine](#another-machine).

When the parts depend on each other, the agent tells each model what the others own and whose work it checks. You can also say so yourself: "`@A` writes it, `@B` reviews `@A`'s change, then `@A` fixes what `@B` found."

## Following the tasks

Each delegated task appears in your thread as a row with its title, its model and how it is doing (working, waiting for an answer, failed, stopped or done). While a task runs, the row has **Stop**. **Open** goes to the task's thread, where you can follow it, answer its questions or take it over.

A strip above the composer counts the thread's tasks, for example "2 working · 1 done". Open it for a list with Stop and Open on each task.

When a task ends, its last reply is posted into your thread, and the agent continues from there. Stopping a task stops only that task. Your thread keeps going.

## Another machine

With a **full-access** link to another of your machines, the agent can run a part there. Mention the machine, and add a model on it if you want a particular one. To link a machine, see [Remote access](remote-access.md).

- The task runs on the other machine, in the project that is a checkout of the same Git repository. If that machine has several such checkouts, or the repository has no remote, the agent has to name the project.
- The task runs in that checkout, not in a new worktree.
- The outcome is posted into your thread, as it is for a task on this machine. If this server restarts while the task runs, it carries on following the task after the restart. If the other machine is offline, it waits and reads the task again later. A task whose thread is gone or whose link was removed is reported as failed.
- The other machine runs the task with its own sign-ins and under its own settings for work no one attends. That machine can read and stop only the tasks this machine started there.
- Your app opens the task's thread only if it is also paired with that machine. Otherwise the row shows the machine's name and how the task is doing.

## Billing

Each task runs on its own model's account: a subscription, an API key, or a model service's key. A task started from a turn you sent counts as attended, like your own turn. A task started by scheduled or webhook work does not, so the provider's setting for work no one attends applies to it, as it does to any unattended run. See [Model services](model-services.md) and the provider pages for how each one bills.

## For agents

Agents get these tools for this (Domovoi's MCP server):

- `orchestrator_capabilities`: the providers and models a task can use, each with the `mention` that picks it. With `environmentId`, the models of a linked machine.
- `delegate_task`: starts a task. `target` takes `providerInstanceId`, `model`, `modelService`, and for a linked machine `environmentId` and optionally `projectId`. `mode: "wait"` waits for the result.
- `task_status` and `task_cancel`: read or stop a task by its `taskId`. Tasks on a linked machine have ids that start with `remote:`.
- `thread_read`: takes a `thread:` mention as `threadId`.
- `environment_links`: the linked machines and whether each one answers now.
