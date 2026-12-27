//! Roles and the permissions each of them grants.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Viewer,
    Operator,
    Administrator,
    Owner,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Viewer => "viewer",
            Self::Operator => "operator",
            Self::Administrator => "administrator",
            Self::Owner => "owner",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        [Self::Viewer, Self::Operator, Self::Administrator, Self::Owner].into_iter().find(|role| role.as_str() == value)
    }

    pub fn allows(self, permission: Permission) -> bool {
        self >= permission.minimum_role()
    }

    pub fn permissions(self) -> Vec<Permission> {
        Permission::ALL.into_iter().filter(|p| self.allows(*p)).collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    View,
    RunProfiles,
    RunProxies,
    RunAutomation,
    InspectNetwork,
    ManageEnvironments,
    ManageProxies,
    ManageAutomation,
    ManageNodes,
    ManageSettings,
    ViewAudit,
    ManageUsers,
}

impl Permission {
    pub const ALL: [Self; 12] = [
        Self::View,
        Self::RunProfiles,
        Self::RunProxies,
        Self::RunAutomation,
        Self::InspectNetwork,
        Self::ManageEnvironments,
        Self::ManageProxies,
        Self::ManageAutomation,
        Self::ManageNodes,
        Self::ManageSettings,
        Self::ViewAudit,
        Self::ManageUsers,
    ];

    pub fn minimum_role(self) -> Role {
        match self {
            Self::View => Role::Viewer,
            Self::RunProfiles | Self::RunProxies | Self::RunAutomation | Self::InspectNetwork => Role::Operator,
            Self::ManageEnvironments
            | Self::ManageProxies
            | Self::ManageAutomation
            | Self::ManageNodes
            | Self::ManageSettings
            | Self::ViewAudit => Role::Administrator,
            Self::ManageUsers => Role::Owner,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roles_are_strictly_ordered() {
        assert_eq!(Role::Viewer.permissions(), vec![Permission::View]);
        assert!(Role::Operator.allows(Permission::RunProxies));
        assert!(!Role::Operator.allows(Permission::ManageProxies));
        assert!(!Role::Administrator.allows(Permission::ManageUsers));
        assert_eq!(Role::Owner.permissions().len(), Permission::ALL.len());
        assert_eq!(Role::parse("root"), None);
    }
}
