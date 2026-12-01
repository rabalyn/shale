# Copied from the owner's zammad-export (dev/finish_seed.rb, MIT, see LICENSE-zammad-export), extended
# for Shale's test stack (ZAM-088, ZAM-090).
# Runs inside the Zammad rails container after seed_zammad.py:
# - spreads the dummy tickets over the last ~14 months,
# - reopens an old ticket: dated 9 months back, closed, then a new article now (ZAM-040),
# - gives the customers the value of the user attribute "Org user number" (bootstrap.rb made it),
# - makes the tokens of the tests: a personal token with `ticket.agent` only (like a real one), one of the
#   same agent without it, and one of a customer. They are printed as NAME=value lines for
#   zammad-env.sh, which keeps them in the stack's own folder.
UserInfo.current_user_id = 1
rng = Random.new(42)
tickets = Ticket.joins(:group).where(groups: { name: ["1st Level", "2nd Level", "Netzwerk"] }).order(:id)
tickets.each_with_index do |t, i|
  start = Time.zone.now - (420 - i * 20 + rng.rand(10)).days
  t.articles.order(:id).each_with_index do |a, j|
    a.update_columns(created_at: start + (j * 5).hours, updated_at: start + (j * 5).hours)
  end
  last = start + (t.articles.count * 5).hours
  t.update_columns(created_at: start, updated_at: last, close_at: (t.state.name == "closed" ? last : nil))
  t.reload.search_index_update_backend
end

# the old ticket: closed 9 months ago, then the customer writes again
old = Ticket.find_by!(title: "Wiederkehrender Druckerfehler im Lager")
nine_months = Time.zone.now - 270.days
old.articles.order(:id).each_with_index do |a, j|
  a.update_columns(created_at: nine_months + (j * 5).hours, updated_at: nine_months + (j * 5).hours)
end
old.update_columns(created_at: nine_months, updated_at: nine_months + 10.hours, close_at: nine_months + 10.hours)
old.reload
Ticket::Article.create!(
  ticket_id: old.id, type: Ticket::Article::Type.find_by!(name: "note"), sender: Ticket::Article::Sender.find_by!(name: "Agent"),
  internal: true, subject: "Wieder aufgetreten", content_type: "text/html",
  body: "<p>Der Fehler ist wieder da, diesmal mit dem neuen Treiber. Ticket wieder geöffnet.</p>"
)
old.reload.update!(state: Ticket::State.find_by!(name: "open"))
old.reload.search_index_update_backend

# the user attribute of the customers (the number in the customer's own organisation)
{ "max.mustermann@kunde.de" => "KD-1001", "erika.musterfrau@kunde.de" => "KD-1002",
  "h.meier@stadtwerke-musterstadt.de" => "SW-2001", "sabine.schulz@stadtwerke-musterstadt.de" => "SW-2002",
  "thomas.becker@beispiel-ag.de" => "BA-3001", "a.fischer@beispiel-ag.de" => "BA-3002" }.each do |email, number|
  u = User.find_by!(email: email)
  u.update!(org_user_number: number)
  u.reload.search_index_update_backend
end

julia = User.find_by!(email: "j.agent@example.com")
max = User.find_by!(email: "max.mustermann@kunde.de")
{ "AGENT_TOKEN" => [julia, %w[ticket.agent]],
  "NOAGENT_TOKEN" => [julia, %w[user_preferences.access_token]],
  "CUSTOMER_TOKEN" => [max, %w[ticket.customer]] }.each do |name, (user, permission)|
  token = Token.create!(action: "api", name: "shale-env-#{name.downcase}", user_id: user.id, persistent: true,
                        preferences: { permission: permission })
  puts "#{name}=#{token.token}"
end
