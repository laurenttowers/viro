function onload(viro)
    local function open()
        viro.navigation.open_view("pulse")
    end

    local function summary()
        local stats = viro.vault.stats()
        return {type="row", children={
            {type="metric", text="Notes", value=stats.notes},
            {type="metric", text="Links", value=stats.links},
            {type="metric", text="Unresolved", value=stats.missing},
        }}
    end

    viro.commands.register({id="show", label="Vault Pulse: open overview", run=open})
    viro.ui.register_slot("dashboard", function()
        return {type="card", children={
            summary(), {type="button", text="Open Vault Pulse", action=open}
        }}
    end)
    viro.ui.register_view({id="pulse", title="Vault Pulse", render=function()
        local rows = {summary()}
        if viro.settings.get("show_orphans") then
            local notes = viro.graph.orphans()
            table.insert(rows, {type="heading", text="Notes without links"})
            if #notes == 0 then
                table.insert(rows, {type="muted", text="No isolated notes found."})
            end
            for i = 1, math.min(#notes, viro.settings.get("max_items")) do
                table.insert(rows, {type="note_link", path=notes[i]})
            end
        end
        return {type="col", children=rows}
    end})
end
