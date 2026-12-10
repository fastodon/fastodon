use crate::vendor::action_view::escape_once_html;

pub struct CollectionBatchRow<'a> {
    pub object_name: &'a str,
    pub id: i64,
    pub collection: &'a str,
}

pub fn render(view: &CollectionBatchRow<'_>) -> String {
    format!(
        "<div class=\"batch-table__row\">\n\
         <label class=\"batch-table__row__select batch-checkbox\">\n\
         <input type=\"checkbox\" value=\"{}\" name=\"{}[collection_ids][]\" id=\"{}_collection_ids_{}\" />\n</label>\n\
         <div class=\"batch-table__row__content\">\n{}\n</div>\n</div>\n",
        view.id,
        escape_once_html(view.object_name),
        escape_once_html(view.object_name),
        view.id,
        view.collection
    )
}
