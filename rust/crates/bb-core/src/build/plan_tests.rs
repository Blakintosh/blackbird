use super::*;
use crate::build::steps::{LightQuality, Zone};
use crate::dvars::LaunchConfig;

const GAME: &str = "C:\\BO3";
const TOOLS: &str = "C:\\BO3";
const DRAGON: &str = "C:\\BO3\\bin\\dragon.exe";

fn map(compile: bool, mode: CompileMode, light: bool, quality: LightQuality, link: bool) -> ProjectSteps {
    ProjectSteps::Map {
        name: "zm_castle_redux".into(),
        steps: MapSteps { compile, compile_mode: mode, light, light_quality: quality, link },
    }
}

fn weapons_mod() -> ProjectSteps {
    let zone = |name: &str, checked| Zone { mod_name: "castle_weapons".into(), name: name.into(), checked };
    ProjectSteps::Mod {
        name: "castle_weapons".into(),
        link: true,
        zones: vec![zone("core", true), zone("extra", false), zone("guns", true)],
    }
}

fn none(_: &str, _: &str) -> Option<StockDependency> {
    None
}

fn carry(_: &str, _: &str) -> Option<StockDependency> {
    Some(StockDependency { marker: "m".into(), assets: 3, sound_aliases: 0 })
}

fn inputs<'a>(
    project: &'a ProjectSteps,
    purpose: Purpose,
    dragon: DragonSetup<'a>,
    stock_carry: &'a dyn Fn(&str, &str) -> Option<StockDependency>,
) -> PlanInputs<'a> {
    PlanInputs {
        modules: Default::default(),
        game_path: GAME,
        tools_path: TOOLS,
        project,
        purpose,
        config: LaunchConfig::Dev,
        dragon,
        compiler: Compiler::default(),
        stock_carry,
        stock_anyway: &[],
    }
}

fn build(language: &str) -> Purpose {
    Purpose::Build { language: language.into(), run: None }
}

fn lines(plan: &BuildPlan) -> Vec<String> {
    plan.steps.iter().map(|s| s.command.to_command_line()).collect()
}

const DRAGON_ON: DragonSetup<'static> = DragonSetup { use_dragon: true, exe: Some(DRAGON), runtime_modules: true };
const NO_DRAGON: DragonSetup<'static> = DragonSetup { use_dragon: false, exe: None, runtime_modules: true };

#[test]
fn bb_build_01_02_03_map_steps() {
    let project = map(true, CompileMode::Full, true, LightQuality::High, true);
    let plan = plan(&inputs(&project, build("english"), NO_DRAGON, &none));
    assert_eq!(
        lines(&plan),
        vec![
            "C:\\BO3\\gdtdb\\gdtdb.exe /update",
            "C:\\BO3\\bin\\cod2map64.exe -platform pc -navmesh -navvolume -loadFrom C:\\BO3\\map_source\\zm\\zm_castle_redux.map C:\\BO3\\share\\raw\\maps\\zm\\zm_castle_redux.d3dbsp",
            "C:\\BO3\\bin\\radiant_modtools.exe -ledSilent +high +localprobes +forceclean +recompute C:\\BO3\\map_source\\zm\\zm_castle_redux.map",
            "C:\\BO3\\bin\\linker_modtools.exe -language english -modsource zm_castle_redux",
        ]
    );
    let descriptions: Vec<&str> = plan.steps.iter().map(|s| s.command.description.as_str()).collect();
    assert_eq!(
        descriptions,
        vec!["Update GDT Database", "Compile zm_castle_redux", "Light zm_castle_redux", "Link zm_castle_redux"]
    );
    assert_eq!(plan.steps[0].kind, StepKind::GdtDb);
    let link = plan.steps[3].link().unwrap();
    assert_eq!(link.header.as_deref(), Some("[launcher] Linking with the stock linker (linker_modtools.exe)."));
    assert_eq!(link.project, "zm_castle_redux");

    let ents = map(true, CompileMode::Ents, true, LightQuality::Low, false);
    let plan = super::plan(&inputs(&ents, build("english"), NO_DRAGON, &none));
    assert!(lines(&plan)[1].contains(" -platform pc -onlyents -loadFrom "));
    assert!(lines(&plan)[2].contains(" -ledSilent +low +localprobes"));
    let medium = map(false, CompileMode::Full, true, LightQuality::Medium, false);
    assert!(lines(&super::plan(&inputs(&medium, build("english"), NO_DRAGON, &none)))[1].contains(" +medium "));
    // Nothing ticked: no gdtdb either.
    let nothing = map(false, CompileMode::Full, false, LightQuality::Medium, false);
    assert!(super::plan(&inputs(&nothing, build("english"), NO_DRAGON, &none)).is_empty());
}

#[test]
fn bb_build_03_05_mod_links_each_ticked_zone_in_one_command() {
    let project = weapons_mod();
    let plan = plan(&inputs(&project, build("All"), NO_DRAGON, &none));
    let all = "-language english -language french -language italian -language spanish -language german -language portuguese -language russian -language polish -language japanese -language traditionalchinese -language simplifiedchinese -language englisharabic";
    assert_eq!(
        lines(&plan),
        vec![
            "C:\\BO3\\gdtdb\\gdtdb.exe /update".to_string(),
            format!("C:\\BO3\\bin\\linker_modtools.exe {all} -fs_game castle_weapons -modsource core"),
            format!("C:\\BO3\\bin\\linker_modtools.exe {all} -fs_game castle_weapons -modsource guns"),
        ]
    );
    assert_eq!(plan.steps[1].command.description, "Link castle_weapons/core");
    // Only the first stock link of a build names the linker.
    assert!(plan.steps[1].link().unwrap().header.is_some());
    assert!(plan.steps[2].link().unwrap().header.is_none());
    assert!(plan.steps.iter().all(|s| !s.command.args.iter().any(|a| a == "-skiploc" || a == "-spawnedchild")));
    // Link unticked: nothing.
    let ProjectSteps::Mod { name, zones, .. } = weapons_mod() else { unreachable!() };
    let off = ProjectSteps::Mod { name, link: false, zones };
    assert!(super::plan(&inputs(&off, build("All"), NO_DRAGON, &none)).is_empty());
}

#[test]
fn bb_build_08_dragon_link_and_fallback() {
    let project = map(false, CompileMode::Full, false, LightQuality::Medium, true);
    let plan = plan(&inputs(&project, build("german"), DRAGON_ON, &none));
    let step = &plan.steps[1];
    assert_eq!(
        step.command.to_command_line(),
        "C:\\BO3\\bin\\dragon.exe -language german -modsource zm_castle_redux -debug -env dev"
    );
    assert_eq!(step.command.description, "Link zm_castle_redux (Dragon)");
    assert!(step.is_dragon());
    assert_eq!(
        step.environment(),
        vec![
            ("TA_GAME_PATH".to_string(), "C:\\BO3\\".to_string()),
            ("TA_TOOLS_PATH".to_string(), "C:\\BO3\\".to_string()),
            ("BBL_REAL_BUILD".to_string(), "1".to_string()),
            ("BO3MT_UPDATES_MANAGED_BY".to_string(), "blackbird".to_string()),
        ]
    );
    let link = step.link().unwrap();
    assert!(link.header.is_none() && link.carry.is_none());
    let fallback = link.fallback.as_ref().unwrap();
    assert_eq!(
        fallback.command.to_command_line(),
        "C:\\BO3\\bin\\linker_modtools.exe -language german -modsource zm_castle_redux"
    );
    assert_eq!(fallback.command.description, "Link zm_castle_redux");
    let fb = fallback.link().unwrap();
    assert!(fb.fell_back && fb.header.is_none() && fb.linker == Linker::Stock);
    assert_eq!(fallback.environment(), vec![("BO3MT_UPDATES_MANAGED_BY".to_string(), "blackbird".to_string())]);

    // Dragon there but switched off: the stock header says so.
    let off = DragonSetup { use_dragon: false, exe: Some(DRAGON), runtime_modules: true };
    let plan = super::plan(&inputs(&project, build("german"), off, &none));
    assert_eq!(
        plan.steps[1].link().unwrap().header.as_deref(),
        Some(
            "[launcher] Linking with the stock linker (linker_modtools.exe). Dragon is installed, but the stock linker is chosen."
        )
    );
    // Switched on but missing: plain stock.
    let missing = DragonSetup { use_dragon: true, exe: None, runtime_modules: true };
    let plan = super::plan(&inputs(&project, build("german"), missing, &none));
    assert_eq!(
        plan.steps[1].link().unwrap().header.as_deref(),
        Some("[launcher] Linking with the stock linker (linker_modtools.exe).")
    );
}

#[test]
fn bb_drag_03_carry_project_asks_before_linking_with_stock() {
    let project = map(false, CompileMode::Full, false, LightQuality::Medium, true);
    let off = DragonSetup { use_dragon: false, exe: Some(DRAGON), runtime_modules: true };
    let ask = inputs(&project, build("english"), off, &carry);
    let PlanDecision::AskStockAnyway(q) = decide(&ask) else { unreachable!("expected a question") };
    assert_eq!(q.links.iter().map(|(link, _)| link.as_str()).collect::<Vec<_>>(), vec!["Link zm_castle_redux"]);
    assert_eq!(
        q.message(),
        "This map uses stock assets carried by Dragon. Install Dragon or switch it on; linking with the stock linker will leave those assets out."
    );
    let refused = plan(&ask);
    let link = refused.steps[1].link().unwrap();
    assert_eq!(
        link.blocked.as_deref(),
        Some(
            "This project uses stock assets that only Dragon can link, and Dragon isn't chosen as the linker, so the stock linker would drop them. Create a local copy in Apex, or choose Dragon as the linker."
        )
    );
    assert!(link.header.is_none());

    // Agreeing covers the links that were listed, not one that needs Dragon since.
    let other = ["Link zm_other".to_string()];
    assert!(matches!(decide(&PlanInputs { stock_anyway: &other, ..ask }), PlanDecision::AskStockAnyway(_)));
    let agreed = ["Link zm_castle_redux".to_string()];
    let publish = inputs(&project, Purpose::PreparePublish, off, &carry);
    assert!(matches!(decide(&PlanInputs { stock_anyway: &agreed, ..publish }), PlanDecision::Ready(_)));
    let anyway = PlanInputs { stock_anyway: &agreed, ..inputs(&project, build("english"), off, &carry) };
    let PlanDecision::Ready(plan) = decide(&anyway) else { unreachable!("expected a plan") };
    let link = plan.steps[1].link().unwrap();
    assert_eq!(
        link.header.as_deref(),
        Some(
            "^3[launcher] Linking with the stock linker (linker_modtools.exe) anyway: the stock assets Dragon carried for this map are left out."
        )
    );
    assert!(link.blocked.is_none() && link.carry.is_none());

    // With Dragon on, a carry project links with Dragon and keeps its marker for the fallback rule.
    let plan = super::plan(&inputs(&project, build("english"), DRAGON_ON, &carry));
    let link = plan.steps[1].link().unwrap();
    assert_eq!(link.linker, Linker::Dragon);
    assert!(link.carry.is_some() && link.blocked.is_none());
}

#[test]
fn bb_build_19_dragon_gets_the_build_profile_and_the_stock_linker_does_not() {
    let project = map(false, CompileMode::Full, false, LightQuality::Medium, true);
    let dragon_line = |p: &PlanInputs| lines(&super::plan(p))[1].clone();
    // Dev: Dragon links a debug build for the dev environment.
    let dev = inputs(&project, build("english"), DRAGON_ON, &none);
    assert_eq!(
        dragon_line(&dev),
        "C:\\BO3\\bin\\dragon.exe -language english -modsource zm_castle_redux -debug -env dev"
    );
    // Ship, and Prepare for publish whatever the config: a release build for ship.
    let ship = PlanInputs { config: LaunchConfig::Ship, ..inputs(&project, build("english"), DRAGON_ON, &none) };
    assert!(dragon_line(&ship).ends_with(" -release -env ship"));
    let publish = inputs(&project, Purpose::PreparePublish, DRAGON_ON, &carry);
    assert!(dragon_line(&publish).ends_with(" -release -env ship"));
    // The stock fallback, and a plain stock link, never get them.
    let fallback = super::plan(&ship).steps[1].link().unwrap().fallback.clone().unwrap();
    assert!(
        !fallback.command.to_command_line().contains("-release")
            && !fallback.command.to_command_line().contains("-env")
    );
    for line in lines(&super::plan(&inputs(&project, build("english"), NO_DRAGON, &none))) {
        assert!(!line.contains("-debug") && !line.contains("-release") && !line.contains("-env"), "{line}");
    }
}

#[test]
fn bb_drag_04_prepare_for_publish_links_with_stock_unless_carry_and_dragon() {
    let project = map(true, CompileMode::Full, true, LightQuality::Medium, false);
    let plan = plan(&inputs(&project, Purpose::PreparePublish, DRAGON_ON, &none));
    assert_eq!(plan.steps.len(), 2);
    assert!(plan.run.is_none());
    let link = &plan.steps[1];
    assert!(
        link.command
            .to_command_line()
            .starts_with("C:\\BO3\\bin\\linker_modtools.exe -language english -language french ")
    );
    assert_eq!(
        link.link().unwrap().header.as_deref(),
        Some(
            "[launcher] Linking with the stock linker (linker_modtools.exe). Prepare for publish always links with it."
        )
    );
    let off = DragonSetup { use_dragon: false, exe: Some(DRAGON), runtime_modules: true };
    let plan = super::plan(&inputs(&project, Purpose::PreparePublish, off, &none));
    assert!(plan.steps[1].link().unwrap().header.as_deref().unwrap().ends_with("the stock linker is chosen."));
    // A carry project with Dragon on links with Dragon.
    let plan = super::plan(&inputs(&project, Purpose::PreparePublish, DRAGON_ON, &carry));
    assert_eq!(plan.steps[1].link().unwrap().linker, Linker::Dragon);
    // A carry project without Dragon is refused (publish doesn't ask).
    let plan = super::plan(&inputs(&project, Purpose::PreparePublish, off, &carry));
    let link = plan.steps[1].link().unwrap();
    assert!(link.blocked.is_some() && link.header.is_none() && link.carry.is_some());
}

#[test]
fn bb_build_14_copy_build_commands_text() {
    let project = map(false, CompileMode::Full, false, LightQuality::Medium, true);
    let run = Command::new(
        "C:\\BO3\\BlackOps3.exe",
        vec!["+set".into(), "fs_game".into(), "zm_castle_redux".into()],
        "Run game",
    );
    let plan = plan(&inputs(&project, Purpose::Build { language: "english".into(), run: Some(run) }, NO_DRAGON, &none));
    assert_eq!(
        plan.commands_text(),
        "# Update GDT Database\r\nC:\\BO3\\gdtdb\\gdtdb.exe /update\r\n\r\n# Link zm_castle_redux\r\nC:\\BO3\\bin\\linker_modtools.exe -language english -modsource zm_castle_redux\r\n\r\n# Run game\r\nC:\\BO3\\BlackOps3.exe +set fs_game zm_castle_redux"
    );
}

#[test]
fn modules_reach_dragon_as_a_request_and_nothing_else_links_them() {
    use crate::build::modules::{LinkModule, ProjectModules};
    let project = map(true, CompileMode::Full, false, LightQuality::High, true);
    let module = LinkModule {
        id: "livewire".into(),
        name: "Livewire".into(),
        version: Some("1.2.0".into()),
        options: [("hotReload".to_string(), true.into())].into(),
        runtime: serde_json::json!({"api": 1}),
    };
    let modules = ProjectModules {
        modules: vec![module],
        need_dragon: vec!["Livewire".into()],
        features: [("luadebug".to_string(), true)].into(),
        compile_env: vec![("TEST_COMPILE".into(), "yes".into())],
        request_path: r"C:\Cache Dir\map_zm_castle_redux.json".into(),
        ..Default::default()
    };
    let bare = lines(&plan(&inputs(&project, build("english"), DRAGON_ON, &none)));
    let with = |purpose, dragon| PlanInputs { modules: modules.clone(), ..inputs(&project, purpose, dragon, &none) };
    let ready = plan(&with(build("english"), DRAGON_ON));
    assert_eq!(lines(&ready)[2], format!(r#"{} -modules "C:\Cache Dir\map_zm_castle_redux.json""#, bare[2]));
    assert_eq!(ready.steps[1].env, modules.compile_env);
    assert!(ready.steps[2].env.contains(&("BO3_LUA_DEBUG".into(), "1".into())));
    let request: serde_json::Value = serde_json::from_str(&ready.steps[2].input.as_ref().unwrap().contents).unwrap();
    assert_eq!(
        request,
        serde_json::json!({"schema": "bo3mt.link-modules/1", "install": TOOLS, "modules": [
            {"id": "livewire", "name": "Livewire", "version": "1.2.0", "options": {"hotReload": true}, "runtime": {"api": 1}}
        ]})
    );
    // Prepare for publish links with Dragon too, and without Dragon there's no build at all.
    let publish = plan(&with(Purpose::PreparePublish, DRAGON_ON));
    assert_eq!(publish.steps[1].link().unwrap().linker, Linker::Dragon);
    let PlanDecision::Refused(why) = decide(&with(build("english"), NO_DRAGON)) else {
        unreachable!("expected a refusal")
    };
    assert!(why.starts_with("Livewire needs Dragon"));
    // A build that doesn't link has nothing to refuse.
    let compile = map(true, CompileMode::Full, false, LightQuality::High, false);
    assert!(matches!(
        decide(&PlanInputs { project: &compile, ..with(build("english"), NO_DRAGON) }),
        PlanDecision::Ready(_)
    ));
}

#[test]
fn bb_cru_01_compile_with_crucible_changes_only_the_program() {
    for mode in [CompileMode::Full, CompileMode::Ents] {
        let project = map(true, mode, false, LightQuality::High, false);
        let stock = plan(&inputs(&project, build("english"), NO_DRAGON, &none)).steps.remove(1);
        let compiler =
            Compiler::Crucible { exe: "C:\\BO3\\bin\\hexagon.exe".into(), header: "^4Crucible".into(), progress: true };
        let crucible =
            plan(&PlanInputs { compiler: compiler.clone(), ..inputs(&project, build("english"), NO_DRAGON, &none) })
                .steps
                .remove(1);
        assert_eq!(stock.command.exe, "C:\\BO3\\bin\\cod2map64.exe");
        assert_eq!(crucible.command.exe, "C:\\BO3\\bin\\hexagon.exe");
        assert_eq!(crucible.command.args, stock.command.args);
        assert_eq!(crucible.command.working_dir(), stock.command.working_dir());
        assert_eq!(crucible.environment(), stock.environment());
        assert_eq!(crucible.command.description, "Compile zm_castle_redux (Crucible)");
        assert_eq!(crucible.kind, StepKind::Compile(compiler));
    }
}
