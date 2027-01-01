//! What the agents of one machine may do on another one. `docs/links.md` is the contract.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use sha2::{Digest, Sha256};

/// More is a larger one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    #[default]
    None,
    Read,
    Ask,
    Edit,
    Auto,
    Full,
}

pub const MAX_PROJECTS: usize = 100;
const MAX_NAME: usize = 100;

/// A link as it is shared. Without a list, it counts for every project.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Right {
    pub level: Level,
    /// The names by the ids, which the machine that is opened up gave.
    pub projects: Option<BTreeMap<String, String>>,
}

#[derive(Serialize, Deserialize)]
struct Project {
    id: String,
    name: String,
}

#[derive(Serialize, Deserialize)]
struct Written {
    level: Level,
    projects: Option<Vec<Project>>,
}

impl Serialize for Right {
    fn serialize<S: serde::Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        let projects = self.projects.as_ref().map(|all| {
            let all = all.iter().map(|(id, name)| Project {
                id: id.clone(),
                name: name.clone(),
            });
            all.collect()
        });
        let level = self.level;
        Written { level, projects }.serialize(to)
    }
}

impl Right {
    /// Anything that is not understood gives nothing. So does a link for no project.
    pub fn read(content: &RawValue) -> Self {
        Self::checked(content.get()).unwrap_or_default()
    }

    /// The problem is for the user.
    pub fn checked(content: &str) -> Result<Self, &'static str> {
        #[derive(Deserialize)]
        struct Given {
            level: Level,
            // Without this field, it would be a right from before there were links.
            projects: serde_json::Value,
        }
        let given: Given =
            serde_json::from_str(content).map_err(|_| "ADE does not know this rule for a link")?;
        let projects: Option<Vec<Project>> =
            serde_json::from_value(given.projects).map_err(|_| "Choose projects from the list")?;
        let Some(projects) = projects else {
            return Ok(Self::of(given.level, None));
        };
        let is_id =
            |id: &str| id.len() == 16 && id.bytes().all(|b| b"0123456789abcdef".contains(&b));
        if projects.len() > MAX_PROJECTS
            || projects.iter().any(|one| {
                !is_id(&one.id) || one.name.is_empty() || one.name.chars().count() > MAX_NAME
            })
        {
            return Err("Choose projects from the list");
        }
        let projects = projects.into_iter().map(|one| (one.id, one.name));
        Ok(Self::of(given.level, Some(projects.collect())))
    }

    fn of(level: Level, projects: Option<BTreeMap<String, String>>) -> Self {
        let is_nothing = level == Level::None || projects.as_ref().is_some_and(BTreeMap::is_empty);
        if is_nothing {
            return Self::default();
        }
        Self { level, projects }
    }

    #[cfg(test)]
    const fn everything() -> Self {
        Self {
            level: Level::Full,
            projects: None,
        }
    }

    /// What both allow.
    pub fn and(&self, other: &Self) -> Self {
        let projects = match (&self.projects, &other.projects) {
            (None, projects) | (projects, None) => projects.clone(),
            (Some(a), Some(b)) => {
                let both = a.iter().filter(|(id, _)| b.contains_key(*id));
                Some(both.map(|(id, name)| (id.clone(), name.clone())).collect())
            }
        };
        Self::of(self.level.min(other.level), projects)
    }

    /// Whether this allows all that the other one does. Names don't count.
    pub fn covers(&self, other: &Self) -> bool {
        let projects = match (&self.projects, &other.projects) {
            (None, _) => true,
            (Some(_), None) => false,
            (Some(own), Some(other)) => other.keys().all(|id| own.contains_key(id)),
        };
        other.level == Level::None || (self.level >= other.level && projects)
    }

    /// The same with the names that this machine has for its projects. Another one can have written
    /// down any name next to an id.
    pub fn named(&self, own: &BTreeMap<String, String>) -> Self {
        let name = |id: &String| {
            let name = own.get(id).cloned();
            name.unwrap_or_else(|| format!("A project that is not here ({id})"))
        };
        let projects = self.projects.as_ref();
        Self {
            level: self.level,
            projects: projects.map(|all| all.keys().map(|id| (id.clone(), name(id))).collect()),
        }
    }

    /// What it allows in this project.
    pub fn in_project(&self, id: &str) -> Level {
        match &self.projects {
            Some(projects) if !projects.contains_key(id) => Level::None,
            _ => self.level,
        }
    }
}

/// How others call a project of this machine. It says nothing about its folder.
pub fn project_id(key: &str) -> String {
    let hash = Sha256::digest(format!("ade-project-1\n{key}"));
    crate::hex(&hash[..8])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn right(text: &str) -> Right {
        Right::checked(text).unwrap_or_default()
    }

    const A: &str = r#"{"id":"00000000000000aa","name":"acme-api"}"#;
    const B: &str = r#"{"id":"00000000000000bb","name":"storefront"}"#;

    #[test]
    fn the_name_of_a_project_should_be_the_one_that_it_has_here() {
        let own = BTreeMap::from([("00000000000000aa".to_owned(), "payroll".to_owned())]);
        let given = right(&format!(r#"{{"level":"read","projects":[{A},{B}]}}"#));
        let named = given.named(&own).projects.unwrap();
        assert_eq!(named["00000000000000aa"], "payroll");
        assert!(named["00000000000000bb"].starts_with("A project that is not here"));
    }

    #[test]
    fn a_right_should_give_nothing_when_it_is_not_clear() {
        for text in [
            "null",
            r#"{"level":"allow","projects":null}"#,
            r#"{"level":"ask"}"#,
            r#"{"level":"full","projects":[]}"#,
            r#"{"level":"full","projects":[{"id":"../x","name":"x"}]}"#,
            r#"{"level":"full","projects":"all"}"#,
            r#"{"level":"none","projects":null}"#,
        ] {
            assert_eq!(right(text), Right::default(), "{text}");
        }
        assert_eq!(
            right(r#"{"level":"read","projects":null}"#).level,
            Level::Read
        );
    }

    #[test]
    fn two_rights_should_allow_what_both_allow() {
        let all = right(r#"{"level":"ask","projects":null}"#);
        let a = right(&format!(r#"{{"level":"full","projects":[{A}]}}"#));
        let both = right(&format!(r#"{{"level":"auto","projects":[{A},{B}]}}"#));
        let b = right(&format!(r#"{{"level":"full","projects":[{B}]}}"#));
        assert_eq!(all.and(&a).level, Level::Ask);
        assert_eq!(all.and(&a).in_project("00000000000000bb"), Level::None);
        assert_eq!(a.and(&both).in_project("00000000000000aa"), Level::Auto);
        assert_eq!(a.and(&b), Right::default());
        assert!(a.covers(&a.and(&both)) && !a.covers(&both) && !both.covers(&a));
        assert!(!a.covers(&all) && !all.covers(&a) && Right::everything().covers(&a));
        assert!(Right::default().covers(&Right::default()) && a.covers(&Right::default()));
        for (one, other) in [(&all, &a), (&a, &both), (&a, &b)] {
            let and = one.and(other);
            assert!(one.covers(&and) && other.covers(&and));
        }
    }

    #[test]
    fn a_right_should_stay_the_same_when_it_is_saved() {
        let a = right(&format!(r#"{{"level":"edit","projects":[{A},{B}]}}"#));
        assert_eq!(right(&serde_json::to_string(&a).unwrap()), a);
        let all = Right::everything();
        assert_eq!(right(&serde_json::to_string(&all).unwrap()), all);
        assert_eq!(project_id("/p/acme-api").len(), 16);
    }
}
