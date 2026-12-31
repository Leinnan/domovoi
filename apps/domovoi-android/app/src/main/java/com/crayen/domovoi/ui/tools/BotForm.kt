package com.crayen.domovoi.ui.tools

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Check
import androidx.compose.material3.Card
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import com.crayen.domovoi.app.BotAction
import com.crayen.domovoi.app.BotEditorView
import com.crayen.domovoi.app.BotFormView
import com.crayen.domovoi.app.BotTemplateView
import com.crayen.domovoi.app.ComposerView
import com.crayen.domovoi.app.Event
import com.crayen.domovoi.core.Core
import com.crayen.domovoi.ui.common.BotPicture
import com.crayen.domovoi.ui.common.CompanionLookFields
import com.crayen.domovoi.ui.common.watch
import com.crayen.domovoi.ui.theme.LocalTints
import com.crayen.domovoi.ui.theme.Space
import com.crayen.domovoi.ui.thread.ModelChoices
import com.crayen.domovoi.ui.thread.ModelSearchField
import com.crayen.domovoi.ui.thread.TraitRow
import com.crayen.domovoi.ui.thread.modelItems

private enum class FormPage { Form, Picture, Template, Model }

/**
 * The form that makes or changes a bot, and the editor of its persona and
 * memory, over whatever is open: the core says when (`BotSheets` on Apple).
 */
@Composable
fun BotDialogs(core: Core) {
    val bots by core.view.bots.watch()
    val composer by core.view.composer.watch()
    val send = { action: BotAction -> core.update(Event.Bots(action)) }
    bots.form?.let { form ->
        FullScreen({ send(BotAction.CloseForm) }) { BotFormScreen(form, bots.templates, composer, core::update) }
    }
    bots.editor?.let { editor ->
        FullScreen({ send(BotAction.CloseEditor) }) { BotEditorScreen(editor, send) }
    }
}

@Composable
private fun FullScreen(close: () -> Unit, content: @Composable () -> Unit) = Dialog(
    onDismissRequest = close,
    properties = DialogProperties(usePlatformDefaultWidth = false, dismissOnClickOutside = false, decorFitsSystemWindows = false),
    content = content,
)

@Composable
fun BotFormScreen(form: BotFormView, templates: List<BotTemplateView>, composer: ComposerView, update: (Event) -> Unit) {
    val isNew = form.formBotId.isEmpty()
    var page by rememberSaveable { mutableStateOf(FormPage.Form) }
    var name by rememberSaveable { mutableStateOf(form.formName) }
    var about by rememberSaveable { mutableStateOf("") }
    var templateId by rememberSaveable { mutableStateOf("") }
    var project by rememberSaveable { mutableStateOf(form.formProject) }
    var permission by rememberSaveable { mutableStateOf(form.formPermission) }
    var mayUsePlan by rememberSaveable { mutableStateOf(form.formMayUsePlan) }
    var ownProjectOnly by rememberSaveable { mutableStateOf(form.formOwnProjectOnly) }
    var paused by rememberSaveable { mutableStateOf(form.formPaused) }
    val send = { action: BotAction -> update(Event.Bots(action)) }
    val back = { if (page == FormPage.Form) send(BotAction.CloseForm) else page = FormPage.Form }
    BackHandler(onBack = back)
    ToolScaffold(
        when (page) {
            FormPage.Form -> if (isNew) "New bot" else "Bot settings"
            FormPage.Picture -> "Picture"
            FormPage.Template -> "Templates"
            FormPage.Model -> "Model"
        },
        onBack = back,
        actions = {
            if (page == FormPage.Form) {
                if (form.formSaving) CircularProgressIndicator(Modifier.padding(end = Space.l))
                else TextButton(
                    onClick = { send(BotAction.SaveForm(name, about, templateId, project, permission, mayUsePlan, ownProjectOnly, paused)) },
                    enabled = name.isNotBlank(),
                ) { Text(if (isNew) "Create" else "Save") }
            }
        },
    ) { padding ->
        when (page) {
            FormPage.Form -> Column(
                Modifier.fillMaxSize().padding(padding).imePadding().verticalScroll(rememberScrollState()).padding(horizontal = Space.l),
                verticalArrangement = Arrangement.spacedBy(Space.m),
            ) {
                if (form.formProblem.isNotEmpty()) Text(form.formProblem, color = MaterialTheme.colorScheme.error)
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.m)) {
                    Box(Modifier.clickable(role = Role.Button, onClickLabel = "Change the picture") { page = FormPage.Picture }.semantics { contentDescription = "Picture" }) {
                        BotPicture(form.formLook, false, 56.dp)
                    }
                    OutlinedTextField(name, { name = it }, Modifier.weight(1f), label = { Text("Name") }, singleLine = true)
                }
                OutlinedButton(onClick = { send(BotAction.ShuffleLook) }) { Text("Shuffle picture") }
                if (isNew) {
                    OutlinedTextField(about, { about = it }, Modifier.fillMaxWidth(), label = { Text("What should it do?") }, minLines = 3)
                    Link("Template", templates.firstOrNull { it.templateId == templateId }?.templateName ?: "None") { page = FormPage.Template }
                    FormNote("It gets a folder of its own, says hello, and learns the rest by talking to you.")
                }
                FormHeading("Agent")
                Link("Model", form.formModel?.label ?: "Choose…") { page = FormPage.Model }
                form.formTraits.forEach { trait -> TraitRow(trait) { send(BotAction.PickOption(trait.id, it)) } }
                if (form.formBlocked.isNotEmpty()) Text(form.formBlocked, color = LocalTints.current.caution, style = MaterialTheme.typography.bodyMedium)
                if (form.formNewChat) FormNote("Another agent starts a new chat. Persona, memory and automations stay, and this chat is kept under Past.")
                if (form.formAsksPlan) FormSwitch("Use my Claude plan for its scheduled work", "Otherwise work nobody started by hand needs an API key.", mayUsePlan) { mayUsePlan = it }
                FormHeading("Work")
                FormChoice("Permissions", form.formPermissions.map { it.value to it.label }, permission) { permission = it }
                FormChoice("Linked project", form.formProjects.map { it.value to it.label }, project) { project = it }
                if (project.isNotEmpty()) FormSwitch("Start work only in this project", "", ownProjectOnly) { ownProjectOnly = it }
                if (!isNew) FormSwitch("Paused", "Its automations and background work don't run.", paused) { paused = it }
                Box(Modifier.padding(bottom = Space.xl))
            }
            FormPage.Picture -> Column(
                Modifier.fillMaxSize().padding(padding).verticalScroll(rememberScrollState()).padding(Space.l),
                verticalArrangement = Arrangement.spacedBy(Space.s),
            ) {
                Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) { BotPicture(form.formLook, false, 112.dp) }
                OutlinedButton(onClick = { send(BotAction.ShuffleLook) }) { Text("Shuffle") }
                CompanionLookFields(form.formLook) { send(BotAction.SetLook(it)) }
            }
            FormPage.Template -> LazyColumn(
                Modifier.fillMaxSize().padding(padding), contentPadding = PaddingValues(Space.l), verticalArrangement = Arrangement.spacedBy(Space.s),
            ) {
                item("none") { TextButton(onClick = { templateId = ""; page = FormPage.Form }) { Text("None") } }
                templates.groupBy { it.templateCategory }.forEach { (category, members) ->
                    item("c/$category") { FormHeading(category) }
                    items(members, key = { it.templateId }) { template ->
                        TemplateCard(template, template.templateId == templateId) {
                            templateId = template.templateId
                            if (name.isBlank()) name = template.templateName
                            page = FormPage.Form
                        }
                    }
                }
            }
            FormPage.Model -> LazyColumn(Modifier.fillMaxSize().padding(padding).imePadding()) {
                val pick = { option: com.crayen.domovoi.app.ModelOption -> send(BotAction.PickModel(option)); page = FormPage.Form }
                item("search") {
                    ModelSearchField(composer.modelQuery, onChange = { update(Event.SetModelQuery(it)) }) {
                        (form.formFavorites.firstOrNull() ?: form.formGroups.firstNotNullOfOrNull { it.models.firstOrNull() })?.let { pick(it.option) }
                    }
                }
                modelItems(ModelChoices(composer.modelQuery, composer.showHiddenModels, form.formFavorites, form.formGroups), update, pick)
            }
        }
    }
}

@Composable
private fun TemplateCard(template: BotTemplateView, chosen: Boolean, pick: () -> Unit) {
    Card(Modifier.fillMaxWidth().clickable(role = Role.Button, onClick = pick)) {
        Column(Modifier.padding(Space.m), verticalArrangement = Arrangement.spacedBy(Space.xs)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(template.templateName, Modifier.weight(1f), fontWeight = FontWeight.Medium)
                if (chosen) Icon(Icons.Filled.Check, "Selected", tint = MaterialTheme.colorScheme.primary)
            }
            FormNote(template.templateSummary)
            if (template.templateSample.isNotEmpty()) Text(template.templateSample, style = MaterialTheme.typography.bodySmall)
            if (template.templateAutomation.isNotEmpty()) FormNote("${template.templateAutomation}, off until you turn it on")
            if (template.templateNeeds.isNotEmpty()) FormNote("Needs ${template.templateNeeds}")
        }
    }
}

@Composable
private fun BotEditorScreen(editor: BotEditorView, send: (BotAction) -> Unit) {
    var text by rememberSaveable { mutableStateOf(editor.editorText) }
    ToolScaffold(
        if (editor.editorMemory) "Memory" else "Persona",
        onBack = { send(BotAction.CloseEditor) },
        actions = { TextButton(onClick = { send(BotAction.SaveEditor(text)) }, enabled = !editor.editorSaving && text != editor.editorText) { Text("Save") } },
    ) { padding ->
        Column(Modifier.fillMaxSize().padding(padding).imePadding().padding(Space.l), verticalArrangement = Arrangement.spacedBy(Space.s)) {
            if (editor.editorProblem.isNotEmpty()) Text(editor.editorProblem, color = MaterialTheme.colorScheme.error)
            OutlinedTextField(text, { text = it }, Modifier.fillMaxSize(), textStyle = MaterialTheme.typography.bodyMedium.copy(fontFamily = FontFamily.Monospace))
        }
    }
}

@Composable
internal fun FormHeading(text: String) {
    Text(text, style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.primary, modifier = Modifier.padding(top = Space.s))
}

@Composable
internal fun FormNote(text: String) {
    Text(text, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
}

@Composable
private fun Link(label: String, value: String, open: () -> Unit) = ListItem(
    headlineContent = { Text(label) },
    trailingContent = { Text(value, style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.primary) },
    colors = ListItemDefaults.colors(containerColor = Color.Transparent),
    modifier = Modifier.clickable(role = Role.Button, onClick = open),
)

@Composable
internal fun FormSwitch(label: String, detail: String, on: Boolean, set: (Boolean) -> Unit) = Row(
    Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.m),
) {
    Column(Modifier.weight(1f)) {
        Text(label)
        if (detail.isNotEmpty()) FormNote(detail)
    }
    Switch(on, set, Modifier.semantics { contentDescription = label })
}

@Composable
internal fun ColumnScope.FormChoice(label: String, options: List<Pair<String, String>>, chosen: String, pick: (String) -> Unit) {
    var open by remember { mutableStateOf(false) }
    Box {
        Link(label, options.firstOrNull { it.first == chosen }?.second ?: chosen) { open = true }
        DropdownMenu(open, { open = false }, Modifier.align(Alignment.CenterEnd)) {
            options.forEach { (value, title) ->
                DropdownMenuItem(
                    text = { Text(title) },
                    trailingIcon = { if (value == chosen) Icon(Icons.Filled.Check, "Selected") },
                    onClick = { open = false; pick(value) },
                )
            }
        }
    }
}
