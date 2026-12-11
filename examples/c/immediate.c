/* Markup and ImGui-style widgets, together through the C ABI. Also compiled as C++ in CI. */
#include "sprig.h"
#include <assert.h>
#include <stdio.h>
#include <string.h>

typedef struct App {
    SprigNode button;
    SprigNode input;
    unsigned clicks;
    bool enabled;
    float volume;
    SprigString *name;
} App;

static SprigStr text(const char *value) {
    SprigStr s = { value, SPRIG_NUL };
    return s;
}

static void controls(SprigUi *ui, void *data) {
    App *app = (App *)data;
    SprigUiResponse r = sprig_ui_button(ui, text("Press###press"));
    app->button = r.node;
    if (r.clicked) ++app->clicks;
    sprig_ui_checkbox(ui, text("Enabled"), &app->enabled);
    sprig_ui_slider(ui, text("Volume"), &app->volume, 0.0f, 1.0f);
    app->input = sprig_ui_input_text(ui, text("Name"), app->name).node;
}

static void frame(SprigUi *ui, void *data) {
    sprig_ui_panel(ui, text("Immediate controls"), controls, data);
}

static SprigNode find_input(SprigDocument *doc, SprigNode node) {
    SprigStr tag = sprig_document_tag(doc, node);
    if (tag.len == 5 && memcmp(tag.ptr, "input", 5) == 0) return node;
    for (SprigNode child = sprig_document_first_child(doc, node); child;
         child = sprig_document_next_sibling(doc, child)) {
        SprigNode found = find_input(doc, child);
        if (found) return found;
    }
    return SPRIG_NO_NODE;
}

int main(void) {
    SprigDocument *doc = sprig_document_from_html(
        "<body><p id=\"markup\">Retained markup</p><input id=\"retained-field\" value=\"before\">"
        "<div id=\"tools\"></div></body>", SPRIG_NUL);
    assert(doc);
    SprigNode retained = sprig_document_element(doc, "markup", SPRIG_NUL);
    SprigNode root = sprig_document_element(doc, "tools", SPRIG_NUL);
    SprigIm *im = sprig_im_new(doc, root);
    SprigCore *core = sprig_core_new(8192);
    App app = { 0, 0, 0, true, 0.5f, NULL };
    app.name = sprig_string_new("hello", SPRIG_NUL);
    assert(im && core && app.name);
    assert(sprig_document_set_theme(doc, "editor", SPRIG_NUL) == SPRIG_OK);
    assert(sprig_im_frame(im, doc, frame, &app) == SPRIG_OK);
    assert(sprig_document_update(doc, 600, 500, 1.0f) != SPRIG_DAMAGE_ERROR);
    assert(sprig_core_update(core, doc) == SPRIG_OK);
    SprigNode original_button = app.button;
    assert(sprig_im_frame(im, doc, frame, &app) == SPRIG_OK);
    assert(app.button == original_button);
    assert(sprig_document_update(doc, 600, 500, 1.0f) == SPRIG_DAMAGE_NONE);

    SprigRect rect;
    assert(sprig_document_element_rect(doc, app.button, &rect) == SPRIG_OK);
    float x = rect.x + rect.width * 0.5f, y = rect.y + rect.height * 0.5f;
    sprig_document_pointer_down(doc, x, y, SPRIG_BUTTON_PRIMARY);
    sprig_document_pointer_up(doc, x, y, SPRIG_BUTTON_PRIMARY);
    assert(sprig_im_frame(im, doc, frame, &app) == SPRIG_OK);
    assert(app.clicks == 1);
    sprig_document_update(doc, 600, 500, 1.0f);

    SprigNode field = find_input(doc, app.input);
    assert(field);
    assert(sprig_document_focus(doc, 1, field));
    sprig_document_text(doc, "!", SPRIG_NUL);
    assert(sprig_im_frame(im, doc, frame, &app) == SPRIG_OK);
    SprigStr name = sprig_string_get(app.name);
    assert(name.len == 6 && memcmp(name.ptr, "hello!", 6) == 0);
    assert(app.clicks == 1);
    assert(sprig_document_element(doc, "markup", SPRIG_NUL) == retained);
    SprigNode retained_field = sprig_document_element(doc, "retained-field", SPRIG_NUL);
    assert(sprig_document_set_value(doc, retained_field, "after", SPRIG_NUL));
    assert(sprig_document_set_text(doc, retained, "Updated markup", SPRIG_NUL) == SPRIG_OK);
    assert(sprig_document_update(doc, 600, 500, 1.0f) != SPRIG_DAMAGE_ERROR);
    assert(sprig_core_update(core, doc) == SPRIG_OK);
    SprigImage image;
    assert(sprig_document_render_cpu(doc, &image) == SPRIG_OK);
    assert(image.width == 600 && image.height == 500);
    sprig_image_free(&image);
    assert(sprig_im_problems(im).len == 0);
    sprig_string_free(app.name);
    sprig_im_free(im);
    sprig_core_free(core);
    sprig_document_free(doc);
    puts("Markup and immediate-mode C API: passed");
    return 0;
}
