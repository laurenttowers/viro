function onload(viro)
    local function count()
        return viro.storage.get("sessions") or 0
    end
    local function start()
        local nextCount = count() + 1
        viro.storage.set("sessions", nextCount)
        viro.ui.notify("Focus session " .. nextCount .. " started")
    end
    viro.commands.register({id="start", label="Quick Focus: start session", key="Ctrl+Alt+J", run=start})
    viro.ui.register_slot("toolbar", function()
        return {type="button", text="Start focus", action=start}
    end)
    viro.ui.register_slot("status", function()
        return {type="badge", text="Focus sessions: " .. count()}
    end)
end
