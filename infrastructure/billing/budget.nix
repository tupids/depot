{...}: let
  notification = type: threshold: {
    comparison_operator = "GREATER_THAN";
    notification_type = type;
    inherit threshold;
    threshold_type = "PERCENTAGE";
    subscriber_email_addresses = ["\${var.runs_on_email}"];
  };
in {
  # The address RunsOn's reports go to, which the environment already holds.
  variable.runs_on_email.type = "string";

  resource.aws_budgets_budget.monthly = {
    name = "tupids-monthly";
    budget_type = "COST";
    time_unit = "MONTHLY";
    # RunsOn's runners only cost while a job runs, a few cents each, so a normal month is far below
    # this.
    limit_amount = "200";
    limit_unit = "USD";
    notification = [
      (notification "ACTUAL" 50)
      (notification "ACTUAL" 100)
      (notification "FORECASTED" 100)
    ];
  };
}
