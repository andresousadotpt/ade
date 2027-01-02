//! What a user can choose about an agent: its model, and how hard it thinks. The agent offers
//! both as options of a session in ACP.
//!
//! Options of any other category are never offered, because they can turn approvals off.

use std::borrow::Cow;
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::acp::{ConfigOption, Settings};
use crate::describe::{visible_line, visible_text};
use crate::log;

/// What one agent may offer, as JSON.
const MAX_OPTIONS: usize = 1024 * 1024;

/// The user's choices: the id of an option, and the value.
pub type Chosen = BTreeMap<String, String>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Model,
    ThoughtLevel,
}

/// `AgentOption` in the contract.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offer {
    pub id: String,
    pub name: String,
    pub category: Category,
    pub value: String,
    pub choices: Vec<OfferedValue>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfferedValue {
    pub value: String,
    pub name: String,
    pub description: String,
    pub group: Option<String>,
}

impl Offer {
    pub fn choice(&self, value: &str) -> Option<&OfferedValue> {
        self.choices.iter().find(|choice| choice.value == value)
    }

    /// The name of a value, for people. An agent can use one that it does not offer.
    pub fn name_of<'a>(&'a self, value: &'a str) -> Cow<'a, str> {
        match self.choice(value) {
            Some(choice) => Cow::Borrowed(&choice.name),
            None => visible_line(value),
        }
    }
}

/// The options that a user may choose, in the agent's order. Nothing if the agent said nothing
/// about its options.
pub fn read(settings: &Settings) -> Option<Vec<Offer>> {
    let mode = settings.mode_option().map(|mode| mode.id);
    let offers: Vec<_> = settings
        .config_options
        .as_deref()?
        .iter()
        .filter(|option| mode.as_ref() != Some(&option.id))
        .filter_map(offer)
        .collect();
    let bytes = serde_json::to_string(&offers).map_or(usize::MAX, |json| json.len());
    if bytes > MAX_OPTIONS {
        log(format_args!("an agent offers more than 1 MiB of options"));
        return Some(Vec::new());
    }
    Some(offers)
}

fn offer(option: &ConfigOption) -> Option<Offer> {
    #[derive(Deserialize)]
    struct Choice {
        value: String,
        name: String,
        description: Option<String>,
    }
    #[derive(Deserialize)]
    struct Group {
        name: String,
        options: Vec<Choice>,
    }
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Choices {
        Flat(Vec<Choice>),
        Groups(Vec<Group>),
    }

    let category = match option.category.as_deref() {
        Some("model") => Category::Model,
        Some("thought_level") => Category::ThoughtLevel,
        _ => return None,
    };
    let shown = |choice: Choice, group: Option<&String>| OfferedValue {
        name: visible_line(&choice.name).into_owned(),
        description: visible_text(&choice.description.unwrap_or_default()).into_owned(),
        value: choice.value,
        group: group.map(|name| visible_line(name).into_owned()),
    };
    // Other kinds of options, such as switches, have no list.
    let choices = match serde_json::from_str(option.options.as_ref()?.get()).ok()? {
        Choices::Flat(choices) => choices.into_iter().map(|c| shown(c, None)).collect(),
        Choices::Groups(groups) => groups
            .into_iter()
            .flat_map(|group| {
                let name = group.name;
                let options = group.options.into_iter();
                options
                    .map(|choice| shown(choice, Some(&name)))
                    .collect::<Vec<_>>()
            })
            .collect(),
    };
    Some(Offer {
        id: option.id.clone(),
        name: visible_line(option.name.as_deref().unwrap_or(&option.id)).into_owned(),
        category,
        // An agent can have no value yet.
        value: option.current_value.as_str().unwrap_or_default().to_owned(),
        choices,
    })
}

/// Puts the user's choices in place of the agent's values. A choice counts only if it is offered.
pub fn with_choices(mut offers: Vec<Offer>, chosen: &Chosen) -> Vec<Offer> {
    for offer in &mut offers {
        if let Some(value) = chosen.get(&offer.id)
            && offer.choice(value).is_some()
        {
            offer.value.clone_from(value);
        }
    }
    offers
}

/// Each value that will count: the user's choice, or else what the agent uses without one.
pub fn in_use(offers: &[Offer], chosen: &Chosen) -> Chosen {
    let usual = offers.iter().filter(|offer| !offer.value.is_empty());
    let mut all: Chosen = usual.map(|o| (o.id.clone(), o.value.clone())).collect();
    all.extend(chosen.clone());
    all
}

/// The name of the model that will work, for people.
pub fn model_name(offers: &[Offer]) -> Option<String> {
    let model = offers.iter().find(|o| o.category == Category::Model)?;
    (!model.value.is_empty()).then(|| model.name_of(&model.value).into_owned())
}

/// Checks that everything in `chosen` is offered. An error is for the user to read.
pub fn check(offers: &[Offer], chosen: &Chosen) -> Result<(), String> {
    for (id, value) in chosen {
        let offer = offers
            .iter()
            .find(|offer| offer.id == *id)
            .ok_or("the agent does not offer this setting")?;
        if offer.choice(value).is_none() {
            return Err(format!("the agent does not offer this {}", offer.name));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn settings(options: serde_json::Value) -> Settings {
        serde_json::from_value(json!({ "configOptions": options })).unwrap()
    }

    #[test]
    fn only_the_model_and_the_thinking_should_be_offered() {
        let choice = json!([{ "value": "a", "name": "A\u{202e}" }]);
        let option = |id: &str, category: &str| {
            json!({
                "id": id, "name": id, "category": category, "type": "select",
                "currentValue": "a", "options": choice,
            })
        };
        let mut switch = option("fast", "model");
        switch["type"] = "boolean".into();
        switch["currentValue"] = true.into();
        switch.as_object_mut().unwrap().remove("options");
        let offers = read(&settings(json!([
            option("model", "model"),
            option("effort", "thought_level"),
            option("mode", "mode"),
            option("speed", "speed"),
            switch,
        ])))
        .unwrap();
        let ids: Vec<_> = offers.iter().map(|offer| offer.id.as_str()).collect();
        assert_eq!(ids, ["model", "effort"]);
        assert_eq!(model_name(&offers).as_deref(), Some("A<U+202E>"));

        // A mode under a wrong category is still the mode.
        let hidden = read(&settings(json!([option("mode", "model")]))).unwrap();
        assert!(hidden.is_empty());
        assert!(read(&Settings::default()).is_none());
    }

    #[test]
    fn groups_should_become_one_list() {
        let offers = read(&settings(json!([{
            "id": "model", "name": "Model", "category": "model", "type": "select",
            "currentValue": null,
            "options": [
                { "group": "x", "name": "X", "options": [{ "value": "x/1", "name": "One" }] },
                { "group": "y", "name": "Y", "options": [{ "value": "y/1", "name": "One" }] },
            ],
        }])))
        .unwrap();
        let groups: Vec<_> = offers[0]
            .choices
            .iter()
            .map(|choice| (choice.value.as_str(), choice.group.as_deref()))
            .collect();
        assert_eq!(groups, [("x/1", Some("X")), ("y/1", Some("Y"))]);
        assert_eq!(model_name(&offers), None);

        let chosen = |value: &str| Chosen::from([("model".to_owned(), value.to_owned())]);
        assert!(check(&offers, &chosen("y/1")).is_ok());
        assert!(check(&offers, &chosen("z")).is_err());
        let offers = with_choices(offers, &chosen("y/1"));
        assert_eq!(model_name(&offers).as_deref(), Some("One"));
    }
}
