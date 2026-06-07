use jiff::Timestamp;

pub(crate) enum SonarEdit {
    Title(String),
    Description(String),
    ShowOn(Option<Timestamp>),
    DoOn(Option<Timestamp>),
    DueOn(Option<Timestamp>),
    Parent(SonarId),
    Area(AreaId),
    State(SonarState)
}

pub(crate) enum AreaEdit {
    Name(String),
    Parent(AreaId)
}

pub(crate) enum Edit {
    Sonar(SonarEdit),
    Area(AreaEdit)
}



// Handles:
// - routing edits either to DB or correct upstream
// - routing reads to DB
// - refreshing upstreams, dedupping, and pushing into DB
pub(crate) struct Core {
}

impl Core {
    // == Sonar ==
    // create sonar
    //
    // update sonar title
    // update sonar description
    // update sonar show_on
    // update sonar do_on
    // update sonar due_on
    // reparent sonar
    // activate/inactivate
    // complete/incomplete
    // archive
    // 
    // get sonar
    //
    // == Area ==
    // create area
    //
    // update area name
    // reparent area
    // 
    // get area

    // Edits routed to upstream will eventually return edited resource, push that into DB
}
