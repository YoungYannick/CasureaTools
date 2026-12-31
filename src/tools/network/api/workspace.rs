use super::{assemble, model::*};

const NAME_LIMIT: usize = 200;

pub fn active(workspace: &Workspace) -> &Tab {
    workspace
        .tabs
        .iter()
        .find(|tab| tab.id == workspace.active_tab)
        .or_else(|| workspace.tabs.first())
        .expect("workspace always has a tab")
}

pub fn active_mut(workspace: &mut Workspace) -> &mut Tab {
    if workspace.tabs.is_empty() {
        workspace.tabs.push(Tab::default());
    }
    let index = workspace
        .tabs
        .iter()
        .position(|tab| tab.id == workspace.active_tab)
        .unwrap_or(0);
    workspace.active_tab = workspace.tabs[index].id.clone();
    &mut workspace.tabs[index]
}

pub fn commit_url(tab: &mut Tab) -> Result<()> {
    let Some(text) = tab.url_text.take() else {
        return Ok(());
    };
    match assemble::parse_url(&text) {
        Ok((base, parsed)) => {
            let existing = std::mem::take(&mut tab.draft.query);
            tab.draft.url = base;
            tab.draft.query = assemble::merge_query(existing, parsed);
            Ok(())
        }
        Err(error) => {
            tab.url_text = Some(text);
            Err(error)
        }
    }
}

pub fn dirty(workspace: &Workspace, tab: &Tab) -> bool {
    let Some(saved) = tab
        .request_id
        .as_deref()
        .and_then(|id| workspace.requests.iter().find(|saved| saved.id == id))
    else {
        return true;
    };
    if saved.folder_id != tab.folder_id || saved.request != tab.draft {
        return true;
    }
    tab.url_text
        .as_deref()
        .is_some_and(|text| text != assemble::query_url(&tab.draft.url, &tab.draft.query))
}

pub fn new_tab(workspace: &mut Workspace, mut tab: Tab) {
    if let Some(id) = &tab.request_id
        && let Some(saved) = workspace.requests.iter().find(|saved| &saved.id == id)
    {
        tab.draft = saved.request.clone();
    }
    workspace.active_tab = tab.id.clone();
    workspace.tabs.push(tab);
}

pub fn open_request(workspace: &mut Workspace, key: &str) -> Result<()> {
    let saved = workspace
        .requests
        .iter()
        .find(|saved| saved.id == key)
        .cloned()
        .ok_or_else(|| {
            ApiError::new("api.reference", "api.request", "api.error_request_missing")
        })?;
    if let Some(tab) = workspace
        .tabs
        .iter()
        .find(|tab| tab.request_id.as_deref() == Some(key))
    {
        workspace.active_tab = tab.id.clone();
        return Ok(());
    }
    let tab = Tab {
        request_id: Some(saved.id),
        folder_id: saved.folder_id,
        draft: saved.request,
        ..Tab::default()
    };
    new_tab(workspace, tab);
    Ok(())
}

pub fn save_request(
    workspace: &mut Workspace,
    tab_id: &str,
    fallback_name: &str,
) -> Result<String> {
    let mut tab = workspace
        .tabs
        .iter()
        .find(|tab| tab.id == tab_id)
        .cloned()
        .ok_or_else(|| ApiError::new("api.reference", "api.tab", "api.error_tab_missing"))?;
    commit_url(&mut tab)?;
    if tab
        .folder_id
        .as_ref()
        .is_some_and(|id| !workspace.folders.iter().any(|folder| &folder.id == id))
    {
        tab.folder_id = None;
    }
    if tab.draft.name.trim().is_empty() {
        tab.draft.name = fallback_name.into();
    }
    if tab.draft.name.chars().count() > 200 {
        return Err(
            ApiError::new("api.name", "api.request_name", "api.error_name_too_long")
                .with("max", 200),
        );
    }
    let key = match tab
        .request_id
        .as_ref()
        .and_then(|id| workspace.requests.iter().position(|saved| &saved.id == id))
    {
        Some(index) => {
            workspace.requests[index].folder_id = tab.folder_id.clone();
            workspace.requests[index].request = tab.draft.clone();
            workspace.requests[index].id.clone()
        }
        None => {
            let id = id();
            workspace.requests.push(SavedRequest {
                id: id.clone(),
                folder_id: tab.folder_id.clone(),
                request: tab.draft.clone(),
            });
            id
        }
    };
    if let Some(active) = workspace.tabs.iter_mut().find(|tab| tab.id == tab_id) {
        active.request_id = Some(key.clone());
        active.folder_id = tab.folder_id;
        active.draft = tab.draft;
        active.url_text = None;
    }
    Ok(key)
}

pub fn create_folder(workspace: &mut Workspace, name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 200 {
        return Err(
            ApiError::new("api.name", "api.folder", "api.error_name_range")
                .with("min", 1)
                .with("max", 200),
        );
    }
    if workspace
        .folders
        .iter()
        .any(|folder| folder.name.eq_ignore_ascii_case(name))
    {
        return Err(ApiError::new(
            "api.name",
            "api.folder",
            "api.error_duplicate_folder",
        ));
    }
    let id = id();
    workspace.folders.push(Folder {
        id: id.clone(),
        name: name.into(),
    });
    Ok(id)
}

pub fn rename(workspace: &mut Workspace, key: &str, name: &str) -> Result<()> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 200 {
        return Err(
            ApiError::new("api.name", "api.name", "api.error_name_range")
                .with("min", 1)
                .with("max", 200),
        );
    }
    if workspace.folders.iter().any(|folder| folder.id == key) {
        if workspace
            .folders
            .iter()
            .any(|other| other.id != key && other.name.eq_ignore_ascii_case(name))
        {
            return Err(ApiError::new(
                "api.name",
                "api.folder",
                "api.error_duplicate_folder",
            ));
        }
        workspace
            .folders
            .iter_mut()
            .find(|folder| folder.id == key)
            .expect("folder checked above")
            .name = name.into();
        return Ok(());
    }
    if let Some(saved) = workspace.requests.iter_mut().find(|saved| saved.id == key) {
        saved.request.name = name.into();
        for tab in &mut workspace.tabs {
            if tab.request_id.as_deref() == Some(key) {
                tab.draft.name = name.into();
            }
        }
        return Ok(());
    }
    Err(ApiError::new(
        "api.reference",
        "api.error_object",
        "api.error_object_missing",
    ))
}

fn copy_name(source: &str, exists: impl Fn(&str) -> bool) -> String {
    let mut index = 2usize;
    loop {
        let suffix = format!(" ({index})");
        let available = NAME_LIMIT.saturating_sub(suffix.chars().count());
        let base = source.chars().take(available).collect::<String>();
        let candidate = format!("{base}{suffix}");
        if !exists(&candidate) {
            return candidate;
        }
        index = index.saturating_add(1);
    }
}

pub fn duplicate(workspace: &mut Workspace, key: &str) -> Result<String> {
    if let Some(folder) = workspace
        .folders
        .iter()
        .find(|folder| folder.id == key)
        .cloned()
    {
        let id = id();
        let name = copy_name(&folder.name, |candidate| {
            workspace
                .folders
                .iter()
                .any(|other| other.name.eq_ignore_ascii_case(candidate))
        });
        workspace.folders.push(Folder {
            id: id.clone(),
            name,
        });
        let requests = workspace
            .requests
            .iter()
            .filter(|saved| saved.folder_id.as_deref() == Some(key))
            .cloned()
            .collect::<Vec<_>>();
        for mut saved in requests {
            saved.id = self::id();
            saved.folder_id = Some(id.clone());
            workspace.requests.push(saved);
        }
        return Ok(id);
    }
    if let Some(saved) = workspace
        .requests
        .iter()
        .find(|saved| saved.id == key)
        .cloned()
    {
        let id = id();
        let mut copy = saved;
        copy.id = id.clone();
        copy.request.name = copy_name(&copy.request.name, |candidate| {
            workspace
                .requests
                .iter()
                .any(|other| other.request.name.eq_ignore_ascii_case(candidate))
        });
        workspace.requests.push(copy);
        return Ok(id);
    }
    Err(ApiError::new(
        "api.reference",
        "api.error_object",
        "api.error_object_missing",
    ))
}

pub fn move_request(workspace: &mut Workspace, key: &str, folder: Option<&str>) -> Result<()> {
    let folder = folder
        .filter(|folder| !folder.is_empty())
        .map(|folder| {
            workspace
                .folders
                .iter()
                .any(|entry| entry.id == folder)
                .then(|| folder.to_string())
                .ok_or_else(|| {
                    ApiError::new("api.reference", "api.folder", "api.error_folder_missing")
                })
        })
        .transpose()?;
    let saved = workspace
        .requests
        .iter_mut()
        .find(|saved| saved.id == key)
        .ok_or_else(|| {
            ApiError::new("api.reference", "api.request", "api.error_request_missing")
        })?;
    saved.folder_id = folder.clone();
    for tab in &mut workspace.tabs {
        if tab.request_id.as_deref() == Some(key) {
            tab.folder_id = folder.clone();
        }
    }
    Ok(())
}

pub fn reorder_folder(workspace: &mut Workspace, key: &str, direction: isize) -> Result<()> {
    let index = workspace
        .folders
        .iter()
        .position(|folder| folder.id == key)
        .ok_or_else(|| ApiError::new("api.reference", "api.folder", "api.error_folder_missing"))?;
    let target = index
        .checked_add_signed(direction)
        .filter(|target| *target < workspace.folders.len())
        .ok_or_else(|| {
            ApiError::new("api.reference", "api.folder", "api.error_folder_move_limit")
        })?;
    workspace.folders.swap(index, target);
    Ok(())
}

pub fn delete(workspace: &mut Workspace, key: &str) -> Result<()> {
    if workspace.folders.iter().any(|folder| folder.id == key) {
        workspace.folders.retain(|folder| folder.id != key);
        for saved in &mut workspace.requests {
            if saved.folder_id.as_deref() == Some(key) {
                saved.folder_id = None;
            }
        }
        for tab in &mut workspace.tabs {
            if tab.folder_id.as_deref() == Some(key) {
                tab.folder_id = None;
            }
        }
        return Ok(());
    }
    if let Some(index) = workspace.requests.iter().position(|saved| saved.id == key) {
        workspace.requests.remove(index);
        for tab in &mut workspace.tabs {
            if tab.request_id.as_deref() == Some(key) {
                tab.request_id = None;
            }
        }
        return Ok(());
    }
    Err(ApiError::new(
        "api.reference",
        "api.error_object",
        "api.error_object_missing",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_are_flat_and_deleting_one_preserves_requests_as_unfiled() {
        let mut workspace = Workspace::default();
        let folder = create_folder(&mut workspace, "Core").unwrap();
        workspace.tabs[0].folder_id = Some(folder.clone());
        workspace.tabs[0].draft.name = "Health".into();
        let tab_id = workspace.active_tab.clone();
        let key = save_request(&mut workspace, &tab_id, "Untitled").unwrap();
        assert_eq!(workspace.folders.len(), 1);
        delete(&mut workspace, &folder).unwrap();
        assert!(workspace.folders.is_empty());
        assert_eq!(workspace.requests[0].folder_id, None);
        assert_eq!(workspace.tabs[0].request_id.as_deref(), Some(key.as_str()));
    }

    #[test]
    fn opening_the_same_saved_request_reuses_its_tab() {
        let mut workspace = Workspace::default();
        workspace.tabs[0].draft.name = "One".into();
        let tab_id = workspace.active_tab.clone();
        let key = save_request(&mut workspace, &tab_id, "Untitled").unwrap();
        open_request(&mut workspace, &key).unwrap();
        assert_eq!(workspace.tabs.len(), 1);
    }

    #[test]
    fn other_drafts_do_not_overwrite_saved_requests() {
        let mut workspace = Workspace::default();
        workspace.tabs[0].draft.url = "http://one/".into();
        let tab_id = workspace.active_tab.clone();
        let key = save_request(&mut workspace, &tab_id, "Untitled").unwrap();
        new_tab(&mut workspace, Tab::default());
        workspace.tabs[0].draft.url = "http://changed/".into();
        assert_eq!(workspace.requests[0].request.url, "http://one/");
        open_request(&mut workspace, &key).unwrap();
        assert_eq!(active(&workspace).draft.url, "http://changed/");
    }

    #[test]
    fn url_edits_stay_literal_until_commit_and_keep_disabled_rows() {
        let mut workspace = Workspace::default();
        let tab = active_mut(&mut workspace);
        tab.draft.url = "http://example.invalid/base".into();
        tab.draft.query = vec![
            Pair::new("enabled", "1"),
            Pair {
                enabled: false,
                name: "off".into(),
                value: "2".into(),
                ..Pair::default()
            },
            Pair::new("second", "3"),
        ];
        tab.url_text = Some("http://example.invalid/base?x=1".into());
        assert_eq!(
            tab.url_text.as_deref(),
            Some("http://example.invalid/base?x=1")
        );
        commit_url(tab).unwrap();
        assert_eq!(tab.url_text, None);
        assert_eq!(tab.draft.url, "http://example.invalid/base");
        assert_eq!(
            tab.draft.query,
            vec![
                Pair::new("x", "1"),
                Pair {
                    enabled: false,
                    name: "off".into(),
                    value: "2".into(),
                    ..Pair::default()
                },
            ]
        );

        tab.url_text = Some("http://example.invalid/?bad=%FF".into());
        let before = tab.draft.clone();
        assert_eq!(commit_url(tab).unwrap_err().code, "url");
        assert_eq!(
            tab.url_text.as_deref(),
            Some("http://example.invalid/?bad=%FF")
        );
        assert_eq!(tab.draft, before);
    }

    #[test]
    fn dirty_state_tracks_new_and_modified_tabs() {
        let mut workspace = Workspace::default();
        assert!(dirty(&workspace, active(&workspace)));
        let tab_id = workspace.active_tab.clone();
        save_request(&mut workspace, &tab_id, "Untitled").unwrap();
        assert!(!dirty(&workspace, active(&workspace)));
        active_mut(&mut workspace).draft.url = "http://changed.invalid/".into();
        assert!(dirty(&workspace, active(&workspace)));
        active_mut(&mut workspace).draft.url = String::new();
        assert!(!dirty(&workspace, active(&workspace)));
        active_mut(&mut workspace).url_text = Some("http://example.invalid/?x=1".into());
        assert!(dirty(&workspace, active(&workspace)));
        new_tab(&mut workspace, Tab::default());
        assert!(dirty(&workspace, active(&workspace)));
    }

    #[test]
    fn duplicate_names_are_unique_and_within_the_length_limit() {
        let mut workspace = Workspace::default();
        let folder = create_folder(&mut workspace, "Core").unwrap();
        let first = duplicate(&mut workspace, &folder).unwrap();
        let second = duplicate(&mut workspace, &folder).unwrap();
        let names = workspace
            .folders
            .iter()
            .map(|folder| folder.name.as_str())
            .collect::<Vec<_>>();
        assert_eq!(names, ["Core", "Core (2)", "Core (3)"]);
        assert_ne!(first, second);

        let long = "a".repeat(200);
        let long_folder = create_folder(&mut workspace, &long).unwrap();
        let long_copy = duplicate(&mut workspace, &long_folder).unwrap();
        let name = &workspace
            .folders
            .iter()
            .find(|folder| folder.id == long_copy)
            .unwrap()
            .name;
        assert_eq!(name.chars().count(), 200);
        assert_eq!(*name, format!("{} (2)", "a".repeat(196)));

        let tab_id = workspace.active_tab.clone();
        workspace.tabs[0].draft.name = "Req".into();
        let request = save_request(&mut workspace, &tab_id, "Untitled").unwrap();
        let request_copy = duplicate(&mut workspace, &request).unwrap();
        let request_second = duplicate(&mut workspace, &request).unwrap();
        let request_name = |workspace: &Workspace, key: &str| {
            workspace
                .requests
                .iter()
                .find(|saved| saved.id == key)
                .unwrap()
                .request
                .name
                .clone()
        };
        assert_eq!(request_name(&workspace, &request_copy), "Req (2)");
        assert_eq!(request_name(&workspace, &request_second), "Req (3)");

        workspace.tabs[0].draft.name = "b".repeat(200);
        save_request(&mut workspace, &tab_id, "Untitled").unwrap();
        let long_request = duplicate(&mut workspace, &request).unwrap();
        let name = request_name(&workspace, &long_request);
        assert_eq!(name.chars().count(), 200);
        assert_eq!(name, format!("{} (2)", "b".repeat(196)));
    }

    #[test]
    fn requests_move_between_flat_folders_and_folders_can_be_reordered() {
        let mut workspace = Workspace::default();
        let first = create_folder(&mut workspace, "First").unwrap();
        let second = create_folder(&mut workspace, "Second").unwrap();
        workspace.tabs[0].folder_id = Some(first.clone());
        workspace.tabs[0].draft.name = "Move me".into();
        let tab_id = workspace.active_tab.clone();
        let request = save_request(&mut workspace, &tab_id, "Untitled").unwrap();
        move_request(&mut workspace, &request, Some(&second)).unwrap();
        assert_eq!(
            workspace.requests[0].folder_id.as_deref(),
            Some(second.as_str())
        );
        assert_eq!(
            workspace.tabs[0].folder_id.as_deref(),
            Some(second.as_str())
        );
        move_request(&mut workspace, &request, None).unwrap();
        assert_eq!(workspace.requests[0].folder_id, None);
        reorder_folder(&mut workspace, &first, 1).unwrap();
        assert_eq!(workspace.folders[0].id, second);
        reorder_folder(&mut workspace, &first, -1).unwrap();
        assert_eq!(workspace.folders[0].id, first);
    }
}
