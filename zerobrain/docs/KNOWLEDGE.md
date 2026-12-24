# Knowledge pack: AI fields for 2027

Researched 2026-12-20 from the sources listed under each field, at Abdul's ask (a reel naming the AI fields expected to boom in 2027). Stored in `knowledge.json`; the Worker (`edge/src/knowledge.ts`) and the laptop (`src/knowledge.rs`) put at most two matching fields into the prompt, with this date, and only when a message is about one of them (keyword phrases count 2, single words 1, at least 2 needed). Everyday messages such as ones about MRA agents, paying a supplier or a building's architecture get none; both sides test the same list.

Syllabus unit 11 (`syllabus.json`) teaches how to use it: date the answer, separate what shipped from promises, and say what a field means for MRA, InsecTech or Aqualight. Each field also has its own test question, checked on both sides.

To refresh: re-read the sources (or newer ones), update the entries and `as_of` in `knowledge.json`, and run `cargo test knowledge` and `cd edge && npx vitest run test/knowledge.test.ts`.

## World models

A world model learns how a place looks and how it changes, so it can simulate a world and predict what an action will do. Google DeepMind released Genie 4 as a research preview on 27 Oct 2026: real-time, photo-real interactive worlds with sound, steered by typed prompts, consistent for about two minutes; only trusted testers so far. World Labs' Marble (generally available since Nov 2025) turns text or photos into 3D worlds you can walk through and export. Details still drift in long runs, and text inside the world is often wrong.

- **For Abdul:** MRA: walk-through previews of a flat or plot from a few photos, and virtual staging, once access opens.
- **For ZeroBrain:** ZeroBrain can explain them and track releases; it would use them only through a provider's API, never on the 8 GB laptop.
- **Watch in 2027:** Longer consistency, public APIs, and their use to train robots and self-driving cars.
- **Test question:** "What is a world model in AI, and what is Genie 4?"
- **Sources:** [TechCrunch: Genie 4 (27 Oct 2026)](https://techcrunch.com/2026/10/27/googles-genie-4-world-model-adds-audio-more-realistic-worlds-and-real-time-steering/); [Latent Space wiki: World Labs](https://latent.space/wiki/world-labs/)

## Spatial intelligence

Spatial intelligence is AI that understands 3D space: where things are, how big they are, and how to move through them. The term comes from Fei-Fei Li. World Labs (Fei-Fei Li's company) shipped Marble, a World API (Jan 2026) and Atlas (early access, Sep 2026), and raised $1 billion in Feb 2026. AMD completed its purchase of World Labs on 16 Nov 2026 (reported at $8.2 billion) and Fei-Fei Li became AMD's chief scientist.

- **For Abdul:** MRA and the worker-housing plan: measuring rooms from a phone video, reading floor plans, and 3D site previews.
- **For ZeroBrain:** ZeroBrain's picture-reading engines can already read a floor plan photo in a basic way; true 3D work needs these newer models through an API.
- **Watch in 2027:** Whether AMD keeps Marble open to the public, and phone apps that scan a room into a usable 3D model.
- **Test question:** "What does spatial intelligence mean, and who is Fei-Fei Li working for now?"
- **Sources:** [Latent Space wiki: World Labs](https://latent.space/wiki/world-labs/); [HPCwire: AMD completes World Labs acquisition (16 Nov 2026)](https://www.hpcwire.com/aiwire/2026/11/16/amd-completes-acquisition-of-world-labs/); [eWeek: AMD to acquire World Labs for $8.2B](https://www.eweek.com/news/amd-acquire-world-labs-8-2b-ai-partnership/)

## Biological foundation models

Biological foundation models are large models trained on DNA, protein or cell data instead of text, so they can read and design biology. Arc Institute's Evo 2 is an open DNA model (7B and 40B sizes) trained on genomes from all domains of life, published in Nature on 4 Mar 2026. It has been used to design phages, score disease risk and classify farm-animal gene variants. 'Virtual cell' models that predict how a cell reacts to a change are the next push (Arc's State model, the Virtual Cell Challenge).

- **For Abdul:** InsecTech: black soldier fly genetics, picking better strains, and studying the gut microbes that turn waste into feed. Evo 2's open weights make that research cheaper.
- **For ZeroBrain:** ZeroBrain can find and explain the papers and draft research questions; the models are far too big to run on the laptop.
- **Watch in 2027:** Virtual cell models that actually predict lab results, and models for insects and farm animals.
- **Test question:** "What is Evo 2?"
- **Sources:** [Arc Institute: Evo 2, one year later](https://arcinstitute.org/news/evo-2-one-year-later)

## Continual learning

Continual learning means a model keeps learning after training without forgetting what it knew. The failure it fights is 'catastrophic forgetting'. Google's Nested Learning (NeurIPS 2025) treats a model as layers that learn at different speeds; its test model Hope beat Titans and a standard transformer on language and memory tests. In 2026 products still mostly get the effect with memory and retrieval rather than by changing the model's weights.

- **For Abdul:** Any assistant that should get better at his businesses week by week, which is what ZeroBrain is built for.
- **For ZeroBrain:** ZeroBrain already learns this way without touching weights: lessons from his corrections, nightly tests, and per-engine scores. That is safer and can be undone with /learn undo.
- **Watch in 2027:** Models that safely update their own weights for one user, and how to undo that when it goes wrong.
- **Test question:** "How can an AI keep learning without forgetting what it knew?"
- **Sources:** [Google Research: Introducing Nested Learning (7 Nov 2025)](https://research.google/blog/introducing-nested-learning-a-new-ml-paradigm-for-continual-learning/)

## Agent economies

An agent economy is AI agents buying, selling and paying on people's behalf, with rules that prove what the person allowed. Google's AP2 (Sep 2025, 60+ partners, handed to the FIDO Alliance in Apr 2026) uses signed mandates: an intent mandate sets limits, a cart mandate authorises one checkout. x402 lets agents pay small amounts over the web in stablecoins: 196 million transactions worth about $42 million by 1 Nov 2026, but only $274,000 in Oct 2026, so real use is still small. OpenAI and Stripe's Agentic Commerce Protocol covers checkout.

- **For Abdul:** Buyers' agents may soon compare flats or feed suppliers for them; clear, machine-readable listings and prices will matter for MRA and InsecTech.
- **For ZeroBrain:** ZeroBrain never pays or buys on its own; every payment stays his step.
- **Watch in 2027:** Whether banks and card networks adopt AP2 widely, and the first real agent-to-agent markets.
- **Test question:** "How do AI agents pay for things?"
- **Sources:** [Spark: Google's AP2](https://www.spark.money/research/google-ap2-agent-payment-protocol); [Fireblocks: the agent economy at a glance (3 Nov 2026)](https://www.fireblocks.com/blog/agent-economy-numbers-x402-data)

## AI scientists

An AI scientist is a system that runs research end to end: ideas, reading, code, experiments, analysis and the write-up. Sakana AI with UBC, Oxford and the Vector Institute published their AI Scientist in Nature (UBC news, 27 Mar 2026): one fully AI-written paper passed peer review at an ICLR workshop. Its weak points: thin ideas, wrong citations, and computer science only so far.

- **For Abdul:** Aqualight (searching battery materials and electrolytes) and InsecTech (designing feed trials) could use AI to plan and screen experiments, but every result still needs a real lab check.
- **For ZeroBrain:** ZeroBrain can draft literature summaries and experiment plans for him to check; it must not present AI-generated findings as proven.
- **Watch in 2027:** AI scientists working in chemistry and biology labs with robots, and who checks their results.
- **Test question:** "Can an AI scientist write a research paper by itself?"
- **Sources:** [UBC Science: New AI scientist conducts its own research (27 Mar 2026)](https://science.ubc.ca/news/2026-03/new-ai-scientist-conducts-its-own-research)

## AI-driven drug discovery

AI-driven drug discovery uses AI to find disease targets and design molecules faster than lab screening alone. Insilico Medicine's rentosertib, found and designed with generative AI, dosed its first Phase III patient (GENESIS-IPF-3, for idiopathic pulmonary fibrosis) as announced on 10 Sep 2026, after Phase IIa showed better lung function over 12 weeks. Google's Isomorphic Labs was still preclinical in Nov 2026, aiming for first trials by the end of 2026. About 90% of drugs that enter human trials still fail.

- **For Abdul:** InsecTech: insect-derived compounds such as chitin and antimicrobial peptides are an area where AI screening could find uses.
- **For ZeroBrain:** ZeroBrain can explain and track this; it must not give medical advice from it.
- **Watch in 2027:** Rentosertib's Phase III result, and Isomorphic Labs' first trial.
- **Test question:** "Which AI-designed drug reached phase 3?"
- **Sources:** [News-Medical: Rentosertib enters Phase III (10 Sep 2026)](https://www.news-medical.net/news/20260910/Generative-AI-driven-drug-Rentosertib-enters-Phase-III-trial-for-idiopathic-pulmonary-fibrosis.aspx); [R&D World: Isomorphic Labs trials timeline (5 Nov 2026)](https://rdworldonline.com/isomorphic-labs-president-says-all-drugs-will-be-ai-designed-as-first-trials-near-a-year-end-target)

## Humanoid robots

Humanoid robots are robots shaped like people, so they can work in spaces built for people. China leads on numbers: Unitree shipped over 5,500 in 2025 and AgiBot passed 10,000 in total by Mar 2026; Figure and Agility shipped about 150 each. Figure says a Figure 03 worked 11 months at BMW's Spartanburg plant moving over 90,000 parts. Tesla had no verified production Optimus as of Jul 2026. Prices: Unitree R1 $5,900, G1 $13,500, 1X NEO $20,000 or $499 a month (pre-orders).

- **For Abdul:** With low labour costs in Bangladesh, humanoids are unlikely to pay off soon in construction or a feed plant; watch Chinese prices.
- **For ZeroBrain:** Nothing for ZeroBrain to run; it can track prices and real deployments.
- **Watch in 2027:** Real factory deployments beyond pilots, and prices under $5,000.
- **Test question:** "Are humanoid robots doing real factory work yet?"
- **Sources:** [Interesting Engineering: the humanoid robot reality check (2026)](https://interestingengineering.com/research/the-humanoid-robot-reality-check); [There's a Robot For That: humanoid robots for sale (updated 3 Dec 2026)](https://theresarobotforthat.com/blog/humanoid-robots-for-sale/)

## Persistent personal agents

A persistent personal agent is an always-on assistant with memory that acts for one person across their apps. 2026 brought many: Grok Bot from SpaceXAI (Aug 2026, with cloud computers and app sign-ins), Meta's Muse (Sep 2026), an upgraded Siri rolling out, and OpenAI expected to follow (Axios, 20 Sep 2026). The open questions are cost and privacy.

- **For Abdul:** This is what ZeroBrain is for him: one assistant across MRA, InsecTech, Aqualight, NINE and the consultancy.
- **For ZeroBrain:** ZeroBrain is one: Telegram, memory shared by laptop and cloud, cloud jobs with the laptop off, and nightly learning. Its edge is that his data stays his, he has the final say on every step that matters, and it runs on free engines.
- **Watch in 2027:** How the big assistants handle privacy and pricing, and which of their features ZeroBrain should copy.
- **Test question:** "What are persistent personal agents?"
- **Sources:** [Axios: the era of the personal agent (20 Sep 2026)](https://axios.com/2026/09/20/ai-assistant-openai-meta-muse-instinct-grok-apple)

## Mechanistic interpretability

Mechanistic interpretability is reverse-engineering what happens inside a model, to see how it reaches an answer. Anthropic open-sourced its circuit-tracing tools on 29 May 2025. Its 2026 work includes turning a model's inner activity into readable text (7 May 2026), emotion-like concepts (2 Apr 2026) and an inner 'workspace' of thoughts that never reach the output (6 Jul 2026). The tools explain pieces of a model, not the whole.

- **For Abdul:** Trust: it is one way to check that an AI is not quietly doing something other than what it says.
- **For ZeroBrain:** ZeroBrain cannot look inside the free engines, so it checks from outside instead: tests, a second model's check, and his corrections.
- **Watch in 2027:** Tools that can audit a whole model before release.
- **Test question:** "What is mechanistic interpretability?"
- **Sources:** [Anthropic: interpretability team research](https://www.anthropic.com/research/team/interpretability); [Anthropic: open-source circuit tracing (29 May 2025)](https://www.anthropic.com/research/open-source-circuit-tracing)

## Post-transformer architectures

Post-transformer architectures are new model designs meant to beat the transformer on speed and memory for long inputs. The main families in 2026: state space and recurrent models (Mamba, RWKV-7), models that learn while they run (Titans, xLSTM), diffusion language models that draft a whole answer and refine it, and hybrids that mix fast layers with some attention (LFM2 on phones; StripedHyena 2 inside Evo 2). As of Dec 2026 nothing has replaced the transformer; hybrids are the practical present.

- **For Abdul:** Cheaper, faster models over time, including ones that can run on a phone or a small laptop.
- **For ZeroBrain:** Small hybrid models could one day run on his 8 GB laptop for private, offline answers.
- **Watch in 2027:** Whether a frontier lab ships a flagship model that is not mainly a transformer.
- **Test question:** "Are transformers being replaced by new architectures?"
- **Sources:** [Towards AI: Post-transformer architectures, a field guide (7 Dec 2026)](https://pub.towardsai.net/post-transformer-architectures-a-field-guide-to-frontier-ai-in-2026-16f576a1bdb4)

## Recursive self-improvement

Recursive self-improvement is AI improving the way AI gets improved, ideally with less and less human help. Real examples so far: Google DeepMind's AlphaEvolve (2025) evolves algorithms and chip designs; Darwin Godel Machines let coding agents rewrite their own code; OpenAI said GPT-5.3-Codex helped build itself (IEEE Spectrum, 7 May 2026). Humans still set the goals and check the results, so the loop is only partly closed. Risks named: a runaway loop and work happening out of public view.

- **For Abdul:** It explains why AI tools keep getting better faster.
- **For ZeroBrain:** ZeroBrain's nightly learning is a small, bounded version: it proposes lessons, tests them, keeps only what passes, and can never change its own safety rules or code.
- **Watch in 2027:** How far labs let models build the next model, and the safety rules around it.
- **Test question:** "What is recursive self-improvement in AI?"
- **Sources:** [IEEE Spectrum: recursive self-improvement (7 May 2026)](https://spectrum.ieee.org/recursive-self-improvement-2676580377)
